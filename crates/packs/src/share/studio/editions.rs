//! Bundled Theme Studio starter palettes, reference editions, and cross-route
//! motion sequencing. Keeps example JSON assets owned inside `crates/packs`.
use std::sync::Arc;

use anyhow::Result;
use irori_pack_scenes::scenes::{
    Edit, Kind, Preset,
    motion::{Event, Motion, Rule},
};
use irori_pack_scenes::surfaces::Template;

use crate::scenes::{check_project, target};
use crate::{PackTarget, ThemeModePref, ThemeSeed};

use super::super::{Media, Scope, Screen};
use super::Design;

/// Named document palettes (never editor chrome tokens).
pub const PALETTES: [(&str, [&str; 4]); 5] = [
    ("Irori", ["#0c0e12", "#141820", "#f1f3f5", "#ff7f45"]),
    ("Lago", ["#09191f", "#112832", "#ebfaf9", "#51dfc2"]),
    ("Íris", ["#151320", "#252138", "#faf6ff", "#c6aaff"]),
    ("Argila", ["#faf5ed", "#eee4d9", "#332621", "#963b23"]),
    ("Arcade", ["#121021", "#251e39", "#fff3df", "#ff9960"]),
];

pub fn palette(index: usize) -> Option<ThemeSeed> {
    let (_, [bg, panel, text, accent]) = *PALETTES.get(index)?;
    Some(ThemeSeed {
        mode: if index == 3 {
            ThemeModePref::Light
        } else {
            ThemeModePref::Dark
        },
        background: bg.into(),
        surface: panel.into(),
        foreground: text.into(),
        accent: accent.into(),
        highlight: None,
    })
}

macro_rules! bundled {
    ($name:literal) => {
        include_str!(concat!(
            "../../../examples/scene_projects/layout/",
            $name,
            ".json"
        ))
    };
}

macro_rules! stage_game {
    ($name:literal) => {
        include_str!(concat!("../../../examples/stage/game/", $name, ".json"))
    };
}

macro_rules! recipe {
    ($name:literal) => {
        include_str!(concat!("../../../examples/stage/", $name, ".json"))
    };
}

pub const EDITIONS: [(&str, Preset, usize, &str); 8] = [
    ("Irori Brasa", Preset::Showcase, 0, bundled!("galeria")),
    ("Irori Órbita", Preset::Cinema, 2, bundled!("orbita")),
    ("Irori Argila", Preset::Compact, 3, bundled!("bolso")),
    ("Irori Console", Preset::Showcase, 0, stage_game!("console")),
    ("Irori Cinema", Preset::Cinema, 2, stage_game!("cinema")),
    ("Irori Minimal", Preset::Compact, 3, stage_game!("minimal")),
    ("Irori Arcade", Preset::Cinema, 4, stage_game!("arcade")),
    (
        "Irori Dashboard",
        Preset::Showcase,
        1,
        stage_game!("dashboard"),
    ),
];

const PANELS: [&str; 5] = [
    recipe!("console"),
    recipe!("cinema"),
    recipe!("minimal"),
    recipe!("arcade"),
    recipe!("dashboard"),
];

/// Strip Big Screen draft state when opening a desktop-only project copy.
/// Preserved `composition.version: 2` scenes remain untouched.
pub fn desktop_project(mut design: Design) -> Design {
    design.draft.scope = Scope::Desktop;
    design.draft.screen = Screen::new(design.draft.desktop.seed.clone());
    design
        .scenes_mut()
        .retain(|id, _| id.starts_with("desktop."));
    design.controls.retain(|target, _| {
        !matches!(
            target,
            irori_addon_options::Target::Home | irori_addon_options::Target::GameAccent
        )
    });
    design
        .files
        .retain(|f| !matches!(f.kind(), Media::AcceptGlyph | Media::MoveCue));
    design
}

pub fn route(id: &str) -> bool {
    matches!(
        id,
        "desktop.game"
            | "desktop.stats"
            | "desktop.wine-prefix"
            | "desktop.emulators"
            | "desktop.downloads"
            | "desktop.library"
            | "screen.home"
            | "screen.library"
            | "screen.launch"
    )
}

/// Apply one bounded sequence to the active family of screens.
pub fn sequence(d: &mut Design, tv: bool, cascade: bool) -> Result<()> {
    for (id, scene) in d.scenes_mut() {
        if !route(id) || (target(id) == PackTarget::Bigpicture) != tv {
            continue;
        }
        let doc = scene.prepare(id)?;
        let event = if doc.template == Template::Launch {
            Event::Launch
        } else {
            Event::Page
        };
        let motion = scene.motion.get_or_insert_with(|| Motion {
            version: 1,
            rules: vec![],
        });
        motion.rules.retain(|rule| rule.event != event);
        let mut order = 0u16;
        let mut add = |target: &str, cover: bool| {
            let mut rule = Rule::preset(event, target, cascade);
            rule.shared_cover = cover;
            rule.delay_ms = if cascade && !cover {
                (order * 24).min(96)
            } else {
                0
            };
            rule.duration_ms = if cascade { 200 } else { 156 };
            order += 1;
            motion.rules.push(rule);
        };
        if let Some(root) = doc
            .root
            .as_ref()
            .filter(|_| matches!(doc.template, Template::Game | Template::Dashboard))
        {
            root.visit(&mut |node, _| {
                if doc.template.slot_events(node.kind).contains(&event) {
                    add(&node.id, node.kind == Kind::Cover);
                }
            });
        } else {
            add("surface", false);
        }
    }
    check_project(&d.scenes)?;
    d.check_options()
}

pub fn edition(i: usize) -> Result<Design> {
    let &(name, preset, index, source) = EDITIONS
        .get(i)
        .ok_or_else(|| anyhow::anyhow!("unknown theme"))?;
    let mut d = desktop_project(Design::starter(preset)?);
    let seed = palette(index).ok_or_else(|| anyhow::anyhow!("unknown palette"))?;
    d.draft.desktop.seed = seed;
    d.draft.name = name.into();
    d.allow_remix = true;
    if i < 3 {
        d.scenes_mut()
            .insert("desktop.game".into(), serde_json::from_str(source)?);
    }
    if preset == Preset::Showcase {
        for (id, scene) in d.scenes_mut() {
            if irori_pack_scenes::surfaces::template(id) == Some(Template::Dashboard) {
                *scene = scene.edited(id, "root", Edit::Direction(Kind::Row))?.0;
            }
        }
    }
    sequence(&mut d, false, preset != Preset::Compact)?;
    if let Some(slot) = i.checked_sub(3) {
        d.scenes_mut()
            .insert("desktop.game".into(), serde_json::from_str(source)?);
        let doc = d.scenes_mut().entry("desktop.library".into()).or_default();
        if slot == 3 {
            *doc = super::compose::prisma()?;
        } else {
            *doc = Default::default();
        }
        let panel_json = PANELS
            .get(slot)
            .ok_or_else(|| anyhow::anyhow!("unknown panel"))?;
        doc.widgets = Some(Arc::new(serde_json::from_str(panel_json)?));
    }
    d.review()?;
    Ok(d)
}
