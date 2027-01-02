use super::*;

#[test]
fn protected_and_inherited_targets_cannot_be_edited_or_redeclared() -> Result<()> {
    let mut registry = Registry::default();
    let confirm = Surface {
        id: "power.off",
        policy: Policy::Protected(Protection::Session),
    };
    let portal = Surface {
        id: "calendar",
        policy: Policy::Inherit,
    };
    let view = Surface {
        id: "calendar.week",
        policy: Policy::Editable(Template::Library),
    };
    registry.register(&[confirm, portal, view])?;
    assert_eq!(registry.editable().collect::<Vec<_>>(), [view]);
    let other = Surface {
        id: "new.item",
        ..view
    };
    assert!(registry.register(&[other, other]).is_err());
    assert!(
        registry
            .register(&[
                other,
                Surface {
                    id: confirm.id,
                    ..view
                }
            ])
            .is_err()
    );
    assert_eq!(registry.get(confirm.id), Some(confirm));
    assert_eq!(registry.get(other.id), None);
    for id in ["", ".id", "UPPER", "a.b..c", "../home", "a.9"] {
        assert!(registry.register(&[Surface { id, ..view }]).is_err());
    }
    Ok(())
}

enum Calendar {
    Year,
    Week(u8),
    Delete,
}

crate::theme_destinations! {
    Calendar {
        Self::Year => "calendar.year": Inherit;
        Self::Week(..) => "calendar.week": Editable(Library);
        Self::Delete => "calendar.delete": Protected(Destructive);
    }
}

#[test]
fn new_feature_has_no_dependency_on_studio() -> anyhow::Result<()> {
    let mut registry = Registry::default();
    registry.register(Calendar::SURFACES)?;
    let week = Calendar::Week(9);
    assert!(matches!(week, Calendar::Week(9)));
    assert_eq!(
        registry.editable().collect::<Vec<_>>(),
        [week.theme_surface()]
    );
    assert_eq!(Calendar::Year.theme_surface().policy, Policy::Inherit);
    assert_eq!(Calendar::Delete.theme_surface().template(), None);
    Ok(())
}
