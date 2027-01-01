use super::*;
use crate::scenes::{
    Kind,
    motion::{Event, Rule},
};

fn example(preset: Preset, allow: bool) -> (Design, PackManifest) {
    let mut d = Design::starter(preset).unwrap();
    d.allow_remix = allow;
    d.draft.name = "Private source".into();
    let m = d.review().unwrap().manifest;
    (d, m)
}

#[test]
fn complete_starters_validate_reopen_and_export_without_granting_copy_rights() {
    for p in [
        Preset::Blank,
        Preset::Cinema,
        Preset::Compact,
        Preset::Showcase,
    ] {
        let mut d = Design::starter(p).unwrap();
        assert!(d.draft.name.is_empty() && !d.allow_remix);
        assert_eq!(d.scenes.len(), EDITABLE.len());
        for &(id, t) in EDITABLE {
            let scene = &d.scenes[id];
            let ready = scene.prepare(id).unwrap();
            let root = ready.root.unwrap();
            if p == Preset::Blank {
                assert!(scene.motion.is_none());
                assert_eq!(
                    root.children.iter().map(|n| n.kind).collect::<Vec<_>>(),
                    t.essential()
                );
            }
            if t == Template::Game {
                assert_eq!(root.find("actions").unwrap().kind, Kind::Actions);
            }
        }
        d.draft.name = "New design".into();
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("starter.irori-draft");
        d.save_new(&file).unwrap();
        let restored = Design::load(&file, false).unwrap();
        assert_eq!(restored, d);
        let review = restored.review().unwrap();
        assert!(!Design::can_copy(review.manifest()));
        review.build().unwrap().test_locally().unwrap();
    }
}

#[test]
fn current_uses_exactly_the_authorized_slots_and_never_promotes_permission() {
    let mut choices = SceneChoices::default();
    for &(id, _) in EDITABLE {
        choices.update(id, |c| {
            c.layout = true;
            c.motion = true;
        });
    }
    let aurora = Design::template().unwrap();
    for (desktop, tv, expected) in [
        (true, true, None),
        (true, false, Some(Scope::BigScreen)),
        (false, true, Some(Scope::Desktop)),
        (false, false, Some(Scope::Both)),
    ] {
        let (mut a, m) = example(Preset::Compact, desktop);
        let (mut b, n) = example(Preset::Showcase, tv);
        a.draft.desktop.seed.accent = "#aa1100".into();
        b.draft.screen.seed.accent = "#00aa11".into();
        let (mut current, blocked) = Design::current(
            Snapshot::desktop(a.draft.desktop.clone(), &m, &choices),
            Some(Snapshot::screen(b.draft.screen.clone(), &n, &choices)),
        )
        .unwrap();
        assert_eq!(blocked, expected);
        assert_eq!(
            current.draft.desktop,
            if desktop {
                a.draft.desktop
            } else {
                aurora.draft.desktop.clone()
            }
        );
        assert_eq!(
            current.draft.screen,
            if tv {
                b.draft.screen
            } else {
                aurora.draft.screen.clone()
            }
        );
        for &(id, _) in EDITABLE {
            let wanted = if target(id) == PackTarget::Desktop {
                desktop.then(|| &a.scenes[id])
            } else {
                tv.then(|| &b.scenes[id])
            };
            assert_eq!(current.scenes.get(id), wanted, "{id}");
        }
        assert!(current.files.is_empty() && current.controls.is_empty() && !current.allow_remix);
        current.draft.name = "New design".into();
        let review = current.review().unwrap();
        let raw = serde_json::to_string(review.manifest()).unwrap();
        assert!(!raw.contains("Private source") && !raw.contains("allow_remix"));
        if !desktop {
            assert!(!raw.contains("#aa1100"));
        }
        if !tv {
            assert!(!raw.contains("#00aa11"));
        }
    }
}

#[test]
fn current_keeps_only_enabled_layout_and_motion_with_resolved_public_options() {
    let (mut d, _) = example(Preset::Compact, true);
    let game = d.scenes_mut().get_mut("desktop.game").unwrap();
    game.motion.as_mut().unwrap().rules = vec![
        Rule::preset(Event::Page, "surface", false),
        Rule::preset(Event::Select, "cover", false),
    ];
    let m = d.review().unwrap().manifest;
    for (layout, motion) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut choices = SceneChoices::default();
        choices.update("desktop.game", |c| {
            c.layout = layout;
            c.motion = motion;
            c.variant = Some("private-name".into());
            c.cover_right = Some(true);
            c.intensity = Some(25);
        });
        let (mut current, fallback) = Design::current(
            Snapshot::desktop(d.draft.desktop.clone(), &m, &choices),
            None,
        )
        .unwrap();
        assert_eq!(fallback, None);
        assert_eq!(current.draft.scope, Scope::Desktop);
        assert_eq!(current.scenes.len(), usize::from(layout || motion));
        if let Some(scene) = current.scenes.get("desktop.game") {
            assert_eq!(scene.composition.is_some(), layout);
            assert_eq!(scene.options.cover_right, layout.then_some(true));
            assert_eq!(scene.options.intensity, motion.then_some(25));
            assert_eq!(
                scene.motion.as_ref().map(|m| m.rules.len()),
                motion.then_some(if layout { 2 } else { 1 })
            );
        }
        current.draft.name = "My theme".into();
        let raw = serde_json::to_string(current.review().unwrap().manifest()).unwrap();
        assert!(!raw.contains("private-name"));
    }
}

#[test]
fn allowed_layout_only_pack_uses_the_builtin_palette_for_a_fresh_copy() {
    let (design, mut m) = example(Preset::Compact, true);
    m.seed = None;
    m.bigpicture = None;
    m.targets = vec![PackTarget::Desktop];
    let copy = Design::copy(&m).unwrap();
    assert_eq!(copy.draft.scope, Scope::Desktop);
    assert_eq!(
        copy.draft.desktop.seed,
        Design::template().unwrap().draft.desktop.seed
    );
    assert_eq!(copy.scenes["desktop.game"], design.scenes["desktop.game"]);
    assert!(!copy.scenes.contains_key("screen.home"));
}
