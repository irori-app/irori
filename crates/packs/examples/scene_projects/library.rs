//! Small optional display controls, with different limits for the two hosts.
use super::*;
use irori_settings_schema::settings::{CoverCaption, Density, ListRowSize, SceneChoice};

pub(super) fn build(root: &Path) -> Result<()> {
    let dir = root.join("components");
    std::fs::create_dir_all(&dir)?;
    let mut project = Design::starter(Preset::Blank)?;
    project.draft.name = "Estante".into();
    project.allow_remix = true;
    for id in ["desktop.library", "screen.library"] {
        let mut scene = Preset::Compact.scene(Template::Library);
        let desktop = id == "desktop.library";
        scene.options.details = Some(true);
        scene.options.density = Some(Density::Comfortable);
        if desktop {
            scene.options.filter_label = Some(true);
            scene.options.caption = Some(CoverCaption::Full);
            scene.options.row_size = Some(ListRowSize::Large);
        }
        let p = scene.prepare(id)?;
        let choice = SceneChoice {
            layout: true,
            details: Some(false),
            ..Default::default()
        };
        for width in [40., 60., 80., 86., 120., 160.] {
            let facts = irori_packs::scenes::Facts {
                usable_rem: width,
                ..Default::default()
            };
            let plan = p.layout(&choice, facts).context("missing library layout")?;
            ensure!(
                plan.get("information").is_none()
                    && plan.get("cards").is_some()
                    && plan.get("filters").is_some(),
                "lost native roles at {width}"
            );
            ensure!(
                plan.display.filter_text(width) == (desktop && width >= 86.),
                "filter label at {width}"
            );
        }
        project.scenes_mut().insert(id.into(), scene);
    }
    let path = dir.join("Estante.irori-draft");
    project.save_new(&path)?;
    let export = Design::load(&path, false)?
        .review()?
        .with_attribution("Irori contributors", "MIT")?
        .build()?;
    export.test_locally()?;
    export.save_new(&dir.join(export.filename()))?;
    println!("Estante: desktop and TV display choices, six widths, controls preserved");
    Ok(())
}
