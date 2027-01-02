use super::*;
use std::path::PathBuf;
#[test]
fn projects_are_bounded_unique_and_most_recent_first() {
    let mut list = vec![];
    let mut d = Design::template().unwrap();
    for name in ["a", "b", "c", "a", "d"] {
        d.draft.desktop.seed.accent = format!("#{name}a0099");
        list = updated(&list, Path::new(name), &d);
    }
    assert_eq!(
        list.iter().map(|p| p.path.clone()).collect::<Vec<_>>(),
        ["d", "a", "c"].map(PathBuf::from)
    );
    assert_eq!(list[0].view.as_ref().unwrap().seed.accent, "#da0099");
    assert_eq!(list[2].view.as_ref().unwrap().seed.accent, "#ca0099");
}
