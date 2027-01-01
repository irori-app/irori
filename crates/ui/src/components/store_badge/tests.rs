use super::*;

fn stores(n: usize) -> Vec<BadgeMark> {
    [
        Runner::Steam,
        Runner::Gog,
        Runner::Legendary,
        Runner::Nile,
        Runner::Itch,
    ][..n]
        .iter()
        .map(|r| BadgeMark::Store(r.clone()))
        .collect()
}

#[test]
fn rows_past_three_badges_end_in_a_count() {
    assert_eq!(badge_row(stores(2), MAX_BADGES).more, 0);
    assert_eq!(badge_row(stores(3), MAX_BADGES).more, 0);
    let four = badge_row(stores(4), MAX_BADGES);
    assert_eq!((four.shown.len(), four.more), (3, 1));
    let five = badge_row(stores(5), MAX_BADGES);
    assert_eq!((five.shown.len(), five.more), (3, 2));
    assert_eq!(five.shown, stores(3));
}

#[test]
fn badges_show_a_mark_where_there_is_one_and_text_elsewhere() {
    let steam = StoreBadge::new(&Runner::Steam);
    assert_eq!(steam.icon, Some(BadgeIcon::Logo(StoreLogo::Steam)));
    assert_eq!(steam.label, None);
    let amazon = StoreBadge::new(&Runner::Nile);
    assert_eq!((amazon.icon, amazon.label), (None, Some("Amazon".into())));
    let ubisoft = StoreBadge::mark(BadgeMark::Launcher("ubisoft".into()));
    assert_eq!(ubisoft.icon, Some(BadgeIcon::Logo(StoreLogo::Ubisoft)));
    let xbox = StoreBadge::mark(BadgeMark::Launcher("xbox".into()));
    assert_eq!((xbox.icon, xbox.label), (None, Some("Xbox".into())));
    let taptap = StoreBadge::mark(BadgeMark::Launcher("taptap".into()));
    assert_eq!(
        (taptap.icon, taptap.label),
        (Some(BadgeIcon::Logo(StoreLogo::TapTap)), None)
    );
    let retroarch = StoreBadge::mark(BadgeMark::Emulator {
        name: "RetroArch · Snes9x".into(),
        engine: Some("retroarch".into()),
    });
    assert_eq!(retroarch.icon, Some(BadgeIcon::Logo(StoreLogo::RetroArch)));
    assert_eq!(retroarch.label, Some("RetroArch · Snes9x".into()));
    let system = StoreBadge::mark(BadgeMark::Emulator {
        name: "SNES".into(),
        engine: None,
    });
    assert_eq!(system.icon, Some(BadgeIcon::Joystick));
}
