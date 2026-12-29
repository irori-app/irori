use super::*;

fn page(name: &str) -> Loads {
    Loads {
        profile: Profile {
            game: GameId::new(Runner::Steam, name),
            language: "pt_BR".into(),
            account: None,
            owners: Vec::new(),
            news: true,
            file_achievements: false,
        },
        slots: HashMap::new(),
        expanded: false,
        visit: Arc::new(()),
    }
}

#[test]
fn a_new_visit_to_the_same_game_cannot_accept_an_old_answer() {
    let mut a = page("10");
    let stale = a.begin(Section::News, 4).unwrap();
    assert!(a.begin(Section::News, 4).is_none());
    let mut b = page("11");
    assert!(!b.accept(&stale, true));
    let mut again = page("10");
    let fresh = again.begin(Section::News, 4).unwrap();
    assert!(!again.accept(&stale, true));
    assert!(again.accept(&fresh, true));
    again.select(None);
    assert!(again.begin(Section::News, 4).is_none());
}

#[test]
fn revisions_cancellation_and_retry_are_independent() {
    let mut a = page("1");
    let local = a.begin(Section::Summary, 0).unwrap();
    let old = a.begin(Section::Achievements, 3).unwrap();
    let live = a.begin(Section::Achievements, 4).unwrap();
    assert!(!a.accept(&old, true));
    assert!(a.accept(&live, true));
    let canceled = a.begin(Section::Backups, 0).unwrap();
    a.select(Some(Section::Wine));
    assert!(!a.accept(&canceled, true));
    let retry = a.begin(Section::Backups, 0).unwrap();
    assert!(a.accept(&retry, false));
    assert_eq!(a.status(Section::Backups), Some(Status::Failed));
    assert!(a.begin(Section::Backups, 0).is_none());
    a.invalidate(Section::Backups);
    assert!(a.begin(Section::Backups, 0).is_some());
    assert!(a.accept(&local, true));
    assert_eq!(a.status(Section::Achievements), Some(Status::Ready));
}

#[test]
fn a_direct_launch_needs_no_secondary_section() {
    let visible =
        |view, tab| Section::visible(view, HeroTab::Overview, tab, HeroZone::ActionBar, false);
    let hero = |hero_tab| {
        Section::visible(
            PageView::Hero,
            hero_tab,
            OptionsTab::Manage,
            HeroZone::TabContent,
            false,
        )
    };
    assert_eq!(hero(HeroTab::Details), Some(Section::Details));
    assert_eq!(visible(PageView::Hero, OptionsTab::Manage), None);
    assert_eq!(hero(HeroTab::News), Some(Section::News));
    assert_eq!(hero(HeroTab::Achievements), Some(Section::Achievements));
    assert_eq!(
        visible(PageView::Options, OptionsTab::Saves),
        Some(Section::Backups)
    );
    assert_eq!(visible(PageView::Options, OptionsTab::Performance), None);
    assert_eq!(
        visible(PageView::Options, OptionsTab::Compatibility),
        Some(Section::Wine)
    );
    assert!(achievement_source(&GameId::new(Runner::Steam, "9"), false));
    assert!(!achievement_source(
        &GameId::new(Runner::Sideload, "9"),
        false
    ));
}
