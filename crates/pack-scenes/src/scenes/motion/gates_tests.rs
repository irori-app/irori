use super::*;
use Signal::*;
#[test]
fn alternatives_exclusions_and_unknowns_match_start() {
    let mut rule = Rule::preset(Event::Select, "cards", true);
    rule.gate = Some(Box::new(Gate {
        all: vec![Focus, Selected],
        any: vec![Provider, Installed],
        not: vec![Loading, Media],
    }));
    let mut facts = Facts {
        focused: Some(true),
        selected: Some(true),
        installed: true,
        ..Default::default()
    };
    assert_eq!(rule.blocked(facts), Some(Reason::Missing(Loading)));
    facts.loading = Some(false);
    assert!(rule.start(facts, 0, Safety::default()).is_some());
    facts.installed = false;
    assert_eq!(rule.blocked(facts), Some(Reason::Any));
    facts.provider = true;
    assert!(rule.blocked(facts).is_none());
    facts.media = true;
    assert_eq!(rule.blocked(facts), Some(Reason::Excluded(Media)));
    assert!(rule.start(facts, 0, Safety::default()).is_none());
    facts.selected = Some(false);
    assert_eq!(rule.blocked(facts), Some(Reason::Required(Selected)));
    let json = serde_json::to_string(&rule).unwrap();
    assert_eq!(rule, serde_json::from_str(&json).unwrap());
}

#[test]
fn contradictory_or_recursive_conditions_cannot_enter_playback() {
    let when = Conditions {
        media: Some(false),
        ..Default::default()
    };
    for value in [
        r#"{"all":["media"]}"#,
        r#"{"not":["focus"],"all":["focus"]}"#,
        r#"{"any":["provider","media"],"not":["provider"]}"#,
        r#"{"all":["wide","wide"]}"#,
    ] {
        assert!(
            serde_json::from_str::<Gate>(value)
                .unwrap()
                .check(when)
                .is_err()
        );
    }
    assert!(serde_json::from_str::<Gate>(r#"{"not":[{"all":["media"]}]}"#).is_err());
    assert!(serde_json::from_str::<Gate>(r#"{"any":["account"]}"#).is_err());
}
