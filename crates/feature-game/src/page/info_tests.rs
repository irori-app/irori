use super::{InfoTab, changelog_excerpt, shown_tab};

#[test]
fn the_leftmost_tab_shows_until_the_user_picks_one() {
    use InfoTab::{About, Achievements, Compatibility, Extras};
    // Extras is there first; Achievements loads in to its left.
    assert_eq!(shown_tab(&[Extras], About, false), Extras);
    assert_eq!(
        shown_tab(&[Achievements, Extras], Extras, false),
        Achievements
    );
    // A pick sticks while its tab exists.
    assert_eq!(shown_tab(&[Achievements, Extras], Extras, true), Extras);
    assert_eq!(shown_tab(&[Compatibility], Extras, true), Compatibility);
    assert_eq!(shown_tab(&[], Extras, true), About);
}

#[test]
fn responsive_bands_scale_padding_inspector_and_main_width() {
    assert_eq!(crate::page::page_pad_x_rem(40.), 1.0);
    assert_eq!(crate::page::page_pad_x_rem(92.), 2.0);
    assert_eq!(crate::page::page_pad_x_rem(128.), 2.5);
    assert_eq!(crate::page::page_pad_x_rem(177.), 3.0);

    assert_eq!(crate::page::side_column_rem(62.), 20.5);
    assert_eq!(crate::page::side_column_rem(92.), 22.5);
    assert_eq!(crate::page::side_column_rem(128.), 25.5);
    assert_eq!(crate::page::side_column_rem(177.), 28.5);

    assert!(crate::page::main_column_rem(62.) < 50.);
    assert!(crate::page::main_column_rem(93.) >= 50.);
}

#[test]
fn changelog_excerpt_cuts_at_a_heading() {
    let html = "<h4>2.0</h4><p>aaaa</p><h4>1.9</h4><p>bbbb</p><h4>1.8</h4>";
    assert_eq!(changelog_excerpt(html, 1000), (html, false));
    assert_eq!(
        changelog_excerpt(html, 10),
        ("<h4>2.0</h4><p>aaaa</p>", true)
    );
    let md = "# 2.0\nfixes\n# 1.9\nmore";
    assert_eq!(changelog_excerpt(md, 3), ("# 2.0\nfixes\n", true));
    assert!(!changelog_excerpt("no headings at all here", 3).1);
}
