use super::*;

#[test]
fn bento_column_count_scales_across_aspect_ratios() {
    assert_eq!(bento_column_count(60.0, 4), 1);
    assert_eq!(bento_column_count(75.9, 4), 1);
    assert_eq!(bento_column_count(76.0, 1), 1);
    assert_eq!(bento_column_count(90.0, 4), 2);
    assert_eq!(bento_column_count(110.0, 4), 2);
    assert_eq!(bento_column_count(132.0, 2), 2);
    assert_eq!(bento_column_count(132.0, 3), 3);
    assert_eq!(bento_column_count(160.0, 4), 3);
}

#[test]
fn greedy_column_packer_balances_launch_without_gaps() {
    let items = vec![
        (3, "command"),
        (2, "streaming"),
        (3, "scripts"),
        (2, "actions"),
    ];
    let packed = pack_bento_columns(items.clone(), 2);
    assert_eq!(packed[0], vec!["command", "actions"]);
    assert_eq!(packed[1], vec!["streaming", "scripts"]);

    let packed_3 = pack_bento_columns(items, 3);
    assert_eq!(packed_3[0], vec!["command"]);
    assert_eq!(packed_3[1], vec!["streaming", "actions"]);
    assert_eq!(packed_3[2], vec!["scripts"]);
}
