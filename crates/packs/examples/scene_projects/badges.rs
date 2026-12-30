//! A small linked-component exercise, separate from the six full themes.
use super::*;
use irori_packs::scenes::{Badge, Facts};
const GAME: &str = "desktop.game";

pub(super) fn build(out: &Path) -> Result<()> {
    let dir = out.join("components");
    std::fs::create_dir(&dir)?;
    let mut project = Design::starter(Preset::Blank)?;
    project.draft.name = "Placar".into();
    project.allow_remix = true;
    let mut scene = Preset::Blank.scene(Template::Game);
    let mut edit = |id: &str, action| -> Result<String> {
        let (next, selected) = scene.edited(GAME, id, action)?;
        scene = next;
        Ok(selected)
    };
    let stack = edit("title", Edit::Wrap(Kind::Stack))?;
    edit(
        &stack,
        appearance(
            Style {
                height: Some(12.),
                ..Default::default()
            },
            false,
        ),
    )?;
    let first = edit(&stack, Edit::Insert(Kind::Layer))?;
    edit(&first, Edit::Caption("Placar".into()))?;
    edit(
        &first,
        Edit::Link {
            name: "Placar".into(),
            credits: "Irori contributors".into(),
            license: "MIT".into(),
        },
    )?;
    let second = edit(&first, Edit::Duplicate)?;
    let third = edit(&second, Edit::Duplicate)?;
    for (key, role, x, y) in [
        (&first, Badge::Star, 4, 35),
        (&second, Badge::Installation, 4, 84),
        (&third, Badge::Achievements, 96, 84),
    ] {
        edit(
            key,
            appearance(
                Style {
                    width_percent: Some(44),
                    max_width: Some(14.),
                    height: Some(1.5),
                    x_percent: Some(x),
                    y_percent: Some(y),
                    badge: Some(role),
                    ..Default::default()
                },
                key == &first,
            ),
        )?;
    }
    let prepared = scene.prepare(GAME)?;
    for width in [30., 40., 60., 80., 120., 215.] {
        let profile = irori_settings_schema::settings::SceneChoice {
            layout: true,
            ..Default::default()
        };
        let plan = prepared
            .layout(
                &profile,
                Facts {
                    usable_rem: width,
                    ..Default::default()
                },
            )
            .context("badge layout")?;
        let root = prepared.root.as_ref().context("missing stack")?;
        ensure!(
            plan.caption_conflict(root).is_none(),
            "overlapping labels at {width} rem"
        );
        for id in [&first, &second, &third] {
            ensure!(plan.get(id).is_some(), "missing {id}");
        }
    }
    project.scenes_mut().insert(GAME.into(), scene);
    let path = dir.join("Placar.irori-draft");
    project.save_new(&path)?;
    let draft = Design::load(&path, false)?;
    let export = draft
        .review()?
        .with_attribution("Irori contributors", "MIT")?
        .build()?;
    export.test_locally()?;
    export.save_new(&dir.join(export.filename()))?;
    println!("Placar: three linked badges, six widths, no focus or caption conflict");
    Ok(())
}

fn appearance(style: Style, shared: bool) -> Edit {
    Edit::Appearance {
        portable: false,
        shared,
        style,
    }
}
