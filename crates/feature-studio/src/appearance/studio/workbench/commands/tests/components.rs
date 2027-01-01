use super::*;
#[test]
fn advanced_gallery_applies_then_customizes_without_touching_the_definition() {
    use scenes::templates::Slot;
    let id = "desktop.library";
    let scene = Preset::Compact.scene(Template::Library);
    let buttons = |scene: &Scene| {
        let root = &scene.composition.as_ref().unwrap().root;
        let node = root.first_of_kind(Kind::Cards).unwrap();
        let i = Inspector {
            scene,
            surface: Surface {
                id,
                policy: Policy::Editable(Template::Library),
            },
            node,
            root,
            resolved: root,
            shared: false,
            variant: None,
            style: node.style,
            displayed: node.style,
        };
        let mut rows = vec![];
        i.properties(
            &Default::default(),
            &mut rows,
            true,
            Facts {
                usable_rem: 80.,
                ..Default::default()
            },
        );
        (
            node.id.clone(),
            rows.into_iter()
                .flatten()
                .filter(|b| b.error.is_none())
                .map(|b| b.action)
                .collect::<Vec<_>>(),
        )
    };
    let (node, actions) = buttons(&scene);
    assert!(actions.contains(&Action::ImportCard));
    let selected = actions
        .into_iter()
        .find_map(|a| match a {
            Action::Change(Edit::Cards(Some(b))) if b.bindings[&Slot::Grid].use_id == "cinema" => {
                Some(b)
            }
            _ => None,
        })
        .unwrap();
    let (applied, _) = scene
        .edited(id, &node, Edit::Cards(Some(selected.clone())))
        .unwrap();
    let (_, actions) = buttons(&applied);
    assert!(actions.contains(&Action::ExportCard("cinema".into())));
    let changed = actions
        .into_iter()
        .find_map(|a| match a {
            Action::Change(Edit::Cards(Some(b)))
                if b.resolve(Slot::Grid)
                    .is_some_and(|(_, v)| v.badges == Some(false)) =>
            {
                Some(b)
            }
            _ => None,
        })
        .unwrap();
    assert_eq!(selected.definitions, changed.definitions);
    assert_eq!(selected.resolve(Slot::Grid).unwrap().1.badges, None);
    let (after, _) = applied
        .edited(id, &node, Edit::Cards(Some(changed)))
        .unwrap();
    assert_eq!(after.composition, scene.composition);
    assert_eq!(after.motion, scene.motion);
}
