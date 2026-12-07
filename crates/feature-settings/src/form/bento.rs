//! Responsive multi-column Bento column packing for single-section per-game settings.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{Context, ParentElement as _, Styled as _, Window};

use super::render::GroupLayout;
use super::{FormTarget, SettingsForm};
use crate::registry::{FieldKind, FieldSpec, PanelKind};

/// Minimum viewport width (in `rem`) for 2-column Game Settings Bento layout.
const TWO_COL_MIN_REM: f32 = 76.0;
/// Minimum viewport width (in `rem`) for 3-column super-wide Bento layout.
const THREE_COL_MIN_REM: f32 = 132.0;

/// Number of Bento columns for `viewport_rem` and `group_count`.
pub(super) fn bento_column_count(viewport_rem: f32, group_count: usize) -> usize {
    if group_count <= 1 || viewport_rem < TWO_COL_MIN_REM {
        1
    } else if viewport_rem >= THREE_COL_MIN_REM && group_count >= 3 {
        3
    } else {
        2
    }
}

/// Greedy shortest-column packer: distributes `(weight, item)` blocks across
/// `col_count` independent columns to avoid empty vertical gaps between cards.
pub(super) fn pack_bento_columns<T>(items: Vec<(usize, T)>, col_count: usize) -> Vec<Vec<T>> {
    let cols_len = col_count.max(1);
    let mut columns: Vec<Vec<T>> = (0..cols_len).map(|_| Vec::new()).collect();
    let mut heights = vec![0usize; cols_len];
    for (weight, item) in items {
        let mut best = 0;
        for col in 1..cols_len {
            if heights[col] < heights[best] {
                best = col;
            }
        }
        columns[best].push(item);
        heights[best] = heights[best].saturating_add(weight.max(1));
    }
    columns
}

fn group_weight(fields: &[&'static FieldSpec]) -> usize {
    fields
        .iter()
        .map(|spec| match spec.kind {
            FieldKind::Panel(_) | FieldKind::Custom(_) => 3,
            FieldKind::Choice(_) => 2,
            _ => 1,
        })
        .sum::<usize>()
        .max(1)
}

fn split_contiguous_groups<'a>(fields: &'a [&'static FieldSpec]) -> Vec<&'a [&'static FieldSpec]> {
    let mut groups = Vec::new();
    let mut start = 0;
    while start < fields.len() {
        let group = fields[start].group;
        let mut end = start + 1;
        while end < fields.len() && fields[end].group == group {
            end += 1;
        }
        groups.push(&fields[start..end]);
        start = end;
    }
    groups
}

impl SettingsForm {
    /// Responsive 2/3-column Bento layout for single-section per-game forms.
    /// Returns `None` on narrow screens, search/multi-section views, or when a
    /// standalone studio panel (`FPS overlay`, `Upscaling`, controller map) owns
    /// the section.
    pub(super) fn render_game_bento(
        &self,
        fields: &[&'static FieldSpec],
        compact_rows: bool,
        first_tight: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::Div> {
        if !matches!(self.target, FormTarget::Game(_)) || fields.is_empty() {
            return None;
        }
        if fields.iter().any(|spec| {
            matches!(
                spec.kind,
                FieldKind::Panel(
                    PanelKind::PerformanceHud
                        | PanelKind::Optiscaler
                        | PanelKind::ButtonMap
                        | PanelKind::GameRemaps
                )
            )
        }) {
            return None;
        }
        let viewport_rem =
            f32::from(irori_ui::style::visible_size(window).width) / f32::from(window.rem_size());
        if viewport_rem < TWO_COL_MIN_REM {
            return None;
        }

        let groups = split_contiguous_groups(fields);

        // Single-group Clips/Replay view: keep enable + recorder status/shortcuts
        // on the left and all capture/buffer controls beside it on the right.
        if groups.len() == 1
            && let Some(replay_ix) = fields
                .iter()
                .position(|spec| matches!(spec.kind, FieldKind::Panel(PanelKind::Replay)))
            && replay_ix + 1 < fields.len()
        {
            let left_fields = &fields[..=replay_ix];
            let right_fields = &fields[replay_ix + 1..];
            let left = self.render_group_panel(
                left_fields,
                GroupLayout {
                    compact_rows,
                    narrow_rail: true,
                    side_by_side: false,
                    first_tight,
                },
                window,
                cx,
            );
            let right = self.render_group_panel_headless(
                right_fields,
                GroupLayout {
                    compact_rows,
                    narrow_rail: true,
                    side_by_side: false,
                    first_tight,
                },
                window,
                cx,
            );
            return Some(
                h_flex()
                    .w_full()
                    .gap_5()
                    .items_start()
                    .child(v_flex().flex_1().min_w_0().children(left))
                    .child(v_flex().flex_1().min_w_0().pt_6().children(right)),
            );
        }

        let col_count = bento_column_count(viewport_rem, groups.len());
        if col_count <= 1 {
            return None;
        }

        let weighted: Vec<(usize, &[&'static FieldSpec])> = groups
            .into_iter()
            .map(|group| (group_weight(group), group))
            .collect();
        let packed = pack_bento_columns(weighted, col_count);

        let mut row = h_flex().w_full().gap_5().items_start();
        for column in packed {
            let mut col_div = v_flex().flex_1().min_w_0();
            for (ix, group) in column.into_iter().enumerate() {
                let panel = self.render_group_panel(
                    group,
                    GroupLayout {
                        compact_rows,
                        narrow_rail: true,
                        side_by_side: false,
                        first_tight: ix == 0 && first_tight,
                    },
                    window,
                    cx,
                );
                col_div = col_div.children(panel);
            }
            row = row.child(col_div);
        }
        Some(row)
    }
}

#[cfg(test)]
mod tests {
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
        // Launch groups: Command (3), Streaming (2), Scripts (3), Actions (2)
        let packed = pack_bento_columns(
            vec![
                (3, "command"),
                (2, "streaming"),
                (3, "scripts"),
                (2, "actions"),
            ],
            2,
        );
        assert_eq!(packed[0], vec!["command", "actions"]);
        assert_eq!(packed[1], vec!["streaming", "scripts"]);

        let packed_3 = pack_bento_columns(
            vec![
                (3, "command"),
                (2, "streaming"),
                (3, "scripts"),
                (2, "actions"),
            ],
            3,
        );
        assert_eq!(packed_3[0], vec!["command"]);
        assert_eq!(packed_3[1], vec!["streaming", "actions"]);
        assert_eq!(packed_3[2], vec!["scripts"]);
    }
}
