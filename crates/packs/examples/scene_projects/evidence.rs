//! Optional offline replay for the examples. A separate process reads the
//! installed files. It cannot inherit a prepared scene or an image cache.
use super::*;
use irori_packs::{
    composition::{PackComposition, PackSlotKind, PrimarySelection},
    scenes::{Facts, Prepared},
};
use irori_settings_schema::settings::{PackSlotsPrefs, SceneChoice};
use std::{fmt::Write as _, fs, io::Write as _, process::Command};

pub(super) fn record(out: &mut String, id: &str, scene: &Prepared) -> Result<()> {
    record_choice(
        out,
        id,
        scene,
        &SceneChoice {
            layout: true,
            motion: true,
            ..Default::default()
        },
    )
}

fn record_choice(out: &mut String, id: &str, scene: &Prepared, choice: &SceneChoice) -> Result<()> {
    for (width, rem) in [
        (960, 16),
        (1199, 16),
        (1200, 16),
        (1201, 16),
        (1280, 16),
        (1280, 24),
        (1920, 32),
        (2520, 16),
        (2560, 16),
        (3440, 24),
    ] {
        for media in [true, false] {
            let scale = rem as f32;
            let facts = Facts {
                usable_rem: width as f32 / scale,
                media,
                provider: true,
                installed: true,
                achievements: true,
                ..Default::default()
            };
            let layout = scene
                .layout(choice, facts)
                .with_context(|| format!("{id} at {width}/{rem}"))?;
            let focus = layout.focus_order().collect::<Vec<_>>();
            let root = scene.root.as_ref().context("missing root")?;
            for (index, n) in layout.nodes.iter().enumerate() {
                let b = n.rect;
                let bounds = [b.x, b.y, b.width, b.height].map(|v| v * scale);
                ensure!(
                    bounds.iter().all(|v| v.is_finite()) && b.width > 0. && b.height > 0.,
                    "{id}.{} invalid box",
                    n.id
                );
                let caption = root.find(n.id).and_then(|node| node.caption.as_deref());
                let tab = focus
                    .iter()
                    .position(|&key| key == n.id)
                    .map_or(0, |i| i + 1);
                writeln!(
                    out,
                    "{id}\t{width}\t{rem}\t{media}\t{index}\t{}\t{}\t{tab}\t{}\t{}\t{:?}",
                    n.id,
                    n.kind.id(),
                    serde_json::to_string(&bounds)?,
                    serde_json::to_string(&caption)?,
                    n.source
                )?;
            }
        }
    }
    Ok(())
}

pub(super) fn read_installed(profile: &Path) -> Result<()> {
    let prefs: PackSlotsPrefs = serde_json::from_slice(&fs::read(profile.join("slots.json"))?)?;
    let service = PacksService::new(profile.join("packs"));
    let user = profile.join("visual.json");
    let personal = if user.try_exists()? {
        let profile: irori_settings_schema::settings::ThemeProfile =
            serde_json::from_slice(&fs::read(user)?)?;
        ensure!(profile.slots == prefs, "saved selection changed");
        Some(profile)
    } else {
        None
    };
    let composition = PackComposition::saved(&service, &prefs);
    let mut actual = String::new();
    for slot in [PackSlotKind::Desktop, PackSlotKind::BigPicture] {
        let pack = composition.get(slot).context("missing saved slot")?;
        ensure!(
            Some(&pack.manifest.id) == prefs.primary_pack.as_ref(),
            "wrong pack after restart"
        );
        let mut issues = vec![];
        let scenes = Compiled::read(&pack.manifest, &mut issues);
        ensure!(issues.is_empty(), "{issues:?}");
        for (id, scene) in &scenes.0 {
            let desktop = irori_packs::scenes::target(id) == irori_packs::PackTarget::Desktop;
            if desktop == (slot == PackSlotKind::Desktop) {
                if let Some(choice) = personal.as_ref().and_then(|p| p.scenes.get(id)) {
                    let current = scene.options.resolve(choice);
                    ensure!(current.cover_right == Some(true), "cover preference lost");
                    record_choice(&mut actual, id, scene, choice)?;
                } else {
                    record(&mut actual, id, scene)?;
                }
            }
        }
    }
    print!("{actual}");
    Ok(())
}

pub(super) fn restart(profile: &Path) -> Result<String> {
    let child = Command::new(std::env::current_exe()?)
        .arg("--inspect-example")
        .arg(profile)
        .env("IRORI_HOME", profile)
        .output()?;
    ensure!(
        child.status.success(),
        "reopen: {}",
        String::from_utf8_lossy(&child.stderr)
    );
    Ok(String::from_utf8(child.stdout)?)
}

pub(super) fn check(
    dir: &Path,
    name: &str,
    profile: &Path,
    manifest: &irori_packs::PackManifest,
    design: &Design,
) -> Result<()> {
    let mut slots = PackSlotsPrefs::default();
    let before = slots.clone();
    PrimarySelection::new(manifest).apply(&mut slots);
    fs::write(profile.join("slots.json"), serde_json::to_vec(&slots)?)?;
    let actual = restart(profile)?;
    let mut expected = String::new();
    for (id, scene) in design.scenes.iter() {
        record(&mut expected, id, &scene.prepare(id)?)?;
    }
    let sorted = |s: &str| {
        let mut lines = s.lines().map(str::to_owned).collect::<Vec<_>>();
        lines.sort_unstable();
        lines
    };
    ensure!(
        !expected.is_empty() && sorted(&actual) == sorted(&expected),
        "logical pixel, order, caption, variant or focus mismatch after restart"
    );
    let service = PacksService::new(profile.join("packs"));
    service.uninstall_cleaning_slots(&manifest.id, Some(&mut slots))?;
    ensure!(
        slots == before && service.list_installed().is_empty(),
        "restore changed profile"
    );
    let mut file = fs::File::create_new(dir.join(format!("{name}.tsv")))?;
    writeln!(
        file,
        "surface\twidth\trem_px\tmedia\torder\tid\trole\tfocus_rank\txywh_px\tcaption_json\tsource"
    )?;
    file.write_all(expected.as_bytes())?;
    println!(
        "{name}: {} logical boxes matched after process restart",
        expected.lines().count()
    );
    Ok(())
}

/// Build an explicitly local queue through the same final review used by the
/// editor. Public metadata lives in the packet, outside the editable design.
pub(super) fn review(
    dir: &Path,
    pack: &irori_packs::share::Export,
) -> Result<irori_packs::catalog::types::ReleaseDetails> {
    let manifest = pack.manifest();
    let queue = dir.join("review");
    fs::create_dir_all(&queue)?;
    let submit = |license: &str| {
        pack.prepare_submission(
            "Irori contributors".into(),
            license.into(),
            format!(">={}", env!("CARGO_PKG_VERSION")),
            format!(
                "{} visual theme example derived from Aurora. Local review only.",
                manifest.name
            ),
        )
    };
    let Err(no_license) = submit("TODO") else {
        anyhow::bail!("placeholder license was accepted");
    };
    ensure!(
        no_license.to_string().contains("license"),
        "unexpected rejection {no_license}"
    );
    let checked = submit("MIT")?;
    let confirmation = checked.confirmation()?;
    let path = queue.join(format!("{}.review.zip", manifest.id));
    ensure!(
        checked.save_new(&path, "not confirmed").is_err() && !path.exists(),
        "unconfirmed local review created a file"
    );
    checked.save_new(&path, &confirmation)?;
    let review = checked.review();
    ensure!(
        review["permissions"].is_null() && review["sha256"] == pack.digest(),
        "unexpected rights or content change"
    );
    println!(
        "{}: declined placeholder license, confirmed corrected packet offline",
        manifest.name
    );
    Ok(serde_json::from_value(review["details"].clone())?)
}
