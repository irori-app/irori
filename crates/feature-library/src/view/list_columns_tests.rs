use super::*;
#[test]
fn columns_recover_from_unknown_ids_and_keep_title_space() {
    assert_eq!(order(&[9, 2, 2, 1]), [2, 1, 0, 3, 4, 5, 6]);
    let mut widths = grid::LIST_COLUMNS;
    adjust_widths(&mut widths, [true; 8], 90., 4.5, &[24; 7], true);
    assert!(widths.iter().sum::<f32>() + 8. + 4.5 + 12. <= 90.);
}

#[test]
fn space_for_missing_files_respects_manual_widths_and_short_titles() {
    let shown = [true, false, true, true, true, true, false, true];
    let widths = |width, steps: &[i8], night| {
        let mut w = grid::LIST_COLUMNS;
        adjust_widths(&mut w, shown, width, 4.5, steps, night);
        w[grid::COL_STATUS]
    };
    let base = grid::LIST_COLUMNS[grid::COL_STATUS];
    assert_eq!(widths(47., &[], true), base + 1.25);
    assert_eq!(widths(70., &[1], true), base);
    assert_eq!(widths(70., &[], false), base);
    assert_eq!(widths(70., &[], true), 10.25);
}

#[test]
fn compact_status_does_not_borrow_from_a_hidden_date_or_manual_columns() {
    let shown = [false, false, false, true, true, false, false, true];
    let mut w = grid::LIST_COLUMNS;
    let before = w.iter().sum::<f32>();
    adjust_widths(&mut w, shown, 40., 4.5, &[], true);
    assert_eq!(w.iter().sum::<f32>(), before);
    assert_eq!(w[grid::COL_LAST_PLAYED], 6.25);
    assert_eq!(w[grid::COL_STATUS], 7.75);
    for (date, manual) in [(false, vec![]), (true, vec![1])] {
        let mut visible = shown;
        visible[grid::COL_LAST_PLAYED] = date;
        let mut w = grid::LIST_COLUMNS;
        adjust_widths(&mut w, visible, 30., 4.5, &manual, true);
        assert_eq!(w, grid::LIST_COLUMNS);
    }
}
