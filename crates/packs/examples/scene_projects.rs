//! Build distributable examples offline, using the same checks as the Studio.
#[path = "scene_projects/access.rs"]
mod access;
#[path = "scene_projects/badges.rs"]
mod badges;
#[path = "scene_projects/evidence.rs"]
mod evidence;
#[path = "scene_projects/library.rs"]
mod library;
#[path = "scene_projects/profiles.rs"]
mod profiles;
#[path = "scene_projects/resources.rs"]
mod resources;
#[path = "scene_projects/update.rs"]
mod update;
use anyhow::{Context, Result, ensure};
use irori_packs::{
    PacksService, regions,
    scenes::{
        Compiled, Edit, Kind, Preset, Scene, Style,
        motion::{Event, Keyframe, Rule},
    },
    share::studio::Design,
    surfaces::{self, Template},
};
use std::path::{Path, PathBuf};

fn orion() -> Result<Scene> {
    let mut scene = Preset::Blank.scene(Template::Game);
    let mut edit = |id: &str, action| -> Result<String> {
        let (next, selection) = scene.edited("desktop.game", id, action)?;
        scene = next;
        Ok(selection)
    };
    let row = edit("title", Edit::Wrap(Kind::Row))?;
    let stage = edit("title", Edit::Wrap(Kind::Stack))?;
    edit(&row, Edit::Insert(Kind::Cover))?;
    edit(&stage, Edit::Insert(Kind::Banner))?;
    let layer = edit(&stage, Edit::Insert(Kind::Layer))?;
    edit(&layer, Edit::Caption("Orion".into()))?;
    edit(
        &layer,
        Edit::Link {
            name: "Orion".into(),
            license: "CC0".into(),
            credits: "Irori".into(),
        },
    )?;
    let copy = edit(&layer, Edit::Duplicate)?;
    for (id, x, y) in [(&layer, 12, 24), (&copy, 65, 70)] {
        edit(
            id,
            Edit::Appearance {
                portable: false,
                shared: id == &layer,
                style: Style {
                    // A caption uses the space left after its width. Preserve
                    // the width chosen by Insert when replacing its style.
                    width_percent: Some(30),
                    x_percent: Some(x),
                    y_percent: Some(y),
                    ..Default::default()
                },
            },
        )?;
    }
    for (portable, width) in [(false, 30), (true, 25)] {
        edit(
            "cover",
            Edit::Appearance {
                portable,
                shared: false,
                style: Style {
                    width_percent: Some(width),
                    aspect: Some(2. / 3.),
                    max_width: Some(if portable { 8. } else { 16. }),
                    ..Default::default()
                },
            },
        )?;
    }
    let mut cover = Rule::preset(Event::Select, "cover", true);
    cover.keyframes = vec![
        Keyframe {
            ease: None,
            at: 45,
            value: 80,
        },
        Keyframe {
            ease: None,
            at: 65,
            value: 80,
        },
    ];
    edit("cover", Edit::Transition(cover))?;
    scene.options.cover_right = Some(true);
    let prepared = scene.prepare("desktop.game")?;
    for width in [40., 60., 80., 120.] {
        let choice = irori_settings_schema::settings::SceneChoice {
            layout: true,
            ..Default::default()
        };
        let facts = irori_packs::scenes::Facts {
            usable_rem: width,
            ..Default::default()
        };
        let plan = prepared.layout(&choice, facts).context("Orion layout")?;
        let a = plan.get(&layer).context("Orion caption")?.rect;
        let b = plan.get(&copy).context("Orion instance")?.rect;
        let frame = plan.get(&stage).context("Orion stack")?.rect;
        ensure!(
            a.x > frame.x
                && a.x + a.width < b.x
                && b.x + b.width < frame.x + frame.width
                && a.y + a.height < b.y,
            "Orion positions collapsed at {width} rem"
        );
    }
    Ok(scene)
}

fn export(dir: &Path, name: &str, preset: Preset, accent: &str) -> Result<()> {
    let mut design = Design::template()?;
    design.draft.name = name.into();
    design.allow_remix = true;
    design.draft.desktop.seed.accent = accent.into();
    design.draft.screen.seed.accent = accent.into();
    let special = matches!(name, "Farol" | "Bolso");
    if special {
        access::tune(&mut design, name == "Bolso");
    }
    let (page, home) = regions::example_regions(preset == Preset::Compact)?;
    design.draft.desktop.game_page = Some(page);
    design.draft.screen.home = Some(home);
    for &(id, template) in surfaces::EDITABLE {
        let mut scene = preset.scene(template);
        if special {
            access::layout(&mut scene, template, name == "Bolso")?;
        } else if template == Template::Game {
            if preset == Preset::Blank {
                scene = orion()?;
            } else {
                scene.options.cover_right = Some(preset == Preset::Showcase);
            }
        }
        design.scenes_mut().insert(id.into(), scene);
    }
    let path = dir.join(format!("{name}.irori-draft"));
    design.save_new(&path)?;
    let reopened = Design::load(&path, false)?;
    ensure!(reopened.scenes == design.scenes, "draft mismatch");
    let pack = reopened
        .review()?
        .with_attribution("Irori contributors", "MIT")?
        .build()?;
    pack.test_locally()?;
    let zip = dir.join(pack.filename());
    pack.save_new(&zip)?;
    let tmp = tempfile::tempdir()?;
    PacksService::new(tmp.path().join("packs")).install_zip(&zip)?;
    let service = PacksService::new(tmp.path().join("packs"));
    let installed = service
        .list_installed()
        .pop()
        .context("missing installed pack")?;
    let mut warnings = Vec::new();
    let compiled = Compiled::read(&installed.manifest, &mut warnings);
    ensure!(
        warnings.is_empty() && compiled.0.len() == design.scenes.len(),
        "restart diagnostics {warnings:?}"
    );
    for (id, scene) in design.scenes.iter() {
        ensure!(
            compiled.0.get(id) == Some(&scene.prepare(id)?),
            "changed scene {id}"
        );
    }
    if std::env::args_os().nth(2).as_deref() == Some(std::ffi::OsStr::new("--measure")) {
        evidence::check(dir, name, tmp.path(), &installed.manifest, &design)?;
        let details = evidence::review(dir, &pack)?;
        if name == "Compacto" {
            update::exercise(dir, reopened, &pack, details)?;
        }
    }
    println!("{}  {} bytes", pack.filename(), pack.size());
    Ok(())
}

fn main() -> Result<()> {
    let out = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .context("supply an empty output directory")?,
    );
    if out == Path::new("--inspect-example") {
        return evidence::read_installed(&PathBuf::from(
            std::env::args_os()
                .nth(2)
                .context("missing example profile")?,
        ));
    }
    std::fs::create_dir_all(&out)?;
    resources::build(&out)?;
    badges::build(&out)?;
    library::build(&out)?;
    for (name, preset, accent) in [
        ("Cinema", Preset::Cinema, "#FFC988"),
        ("Compacto", Preset::Compact, "#90E4D4"),
        ("Vitrine", Preset::Showcase, "#C4B3FF"),
        ("Orion", Preset::Blank, "#FFADB9"),
        ("Farol", Preset::Showcase, "#FFED4B"),
        ("Bolso", Preset::Compact, "#65F2DB"),
    ] {
        export(&out, name, preset, accent).context(name)?;
    }
    if std::env::args_os().nth(2).as_deref() == Some(std::ffi::OsStr::new("--measure")) {
        profiles::generate(&out)?;
    }
    Ok(())
}
