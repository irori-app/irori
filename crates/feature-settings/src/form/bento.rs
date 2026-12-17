//! Responsive multi-column Bento column packing for single-section per-game settings.

use gpui_kit::component::{Size, h_flex, v_flex};
use gpui_kit::{Context, ElementId, ParentElement as _, Styled as _, Window, rems};
use irori_ui::components::CapsuleBtnVariant;
use serde_json::Value;

use super::render::{GroupLayout, capsule_btn, viewport_rem};
use super::{FormTarget, SettingsForm};
use crate::registry::{FieldKind, FieldSection, FieldSpec, PanelKind};

const TWO_COL_MIN_REM: f32 = 76.0;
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
        let best = (0..cols_len).min_by_key(|&col| heights[col]).unwrap_or(0);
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

fn merge_groups_by_key(fields: &[&'static FieldSpec]) -> Vec<Vec<&'static FieldSpec>> {
    let mut groups: Vec<(&'static str, Vec<&'static FieldSpec>)> = Vec::new();
    for &spec in fields {
        if let Some((_, list)) = groups.iter_mut().find(|(g, _)| *g == spec.group) {
            list.push(spec);
        } else {
            groups.push((spec.group, vec![spec]));
        }
    }
    groups.into_iter().map(|(_, list)| list).collect()
}

impl SettingsForm {
    /// Stack the connected-controller strip full-width above the live tester
    /// on `Settings -> Controller -> Test`.
    pub(super) fn render_controller_responsive(
        &self,
        fields: &[&'static FieldSpec],
        compact_rows: bool,
        first_tight: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::Div> {
        let (mut ctrl, mut test, mut has_other) = (Vec::new(), Vec::new(), false);
        for &spec in fields {
            match spec.group {
                "settings.group.controller" => ctrl.push(spec),
                "settings.group.controller_test" => test.push(spec),
                _ => has_other = true,
            }
        }
        if test.is_empty() || has_other {
            return None;
        }
        let mk_layout = |tight| GroupLayout {
            compact_rows,
            narrow_rail: false,
            side_by_side: false,
            first_tight: tight,
        };
        Some(
            v_flex()
                .w_full()
                .min_w_0()
                .gap_3()
                .children(self.render_group_panel(&ctrl, mk_layout(first_tight), window, cx))
                .children(self.render_group_panel(&test, mk_layout(false), window, cx)),
        )
    }

    /// Responsive 2/3-column Bento layout for single-section per-game forms.
    pub(super) fn render_game_bento(
        &self,
        fields: &[&'static FieldSpec],
        compact_rows: bool,
        first_tight: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::Div> {
        if !matches!(self.target, FormTarget::Game(_) | FormTarget::Defaults)
            || fields.is_empty()
            || fields.iter().any(|spec| {
                matches!(
                    spec.kind,
                    FieldKind::Panel(
                        PanelKind::PerformanceHud
                            | PanelKind::Optiscaler
                            | PanelKind::ButtonMap
                            | PanelKind::GameRemaps
                            | PanelKind::Replay
                    )
                )
            })
        {
            return None;
        }
        let v_rem = viewport_rem(window);
        if v_rem < TWO_COL_MIN_REM {
            return None;
        }
        let groups = merge_groups_by_key(fields);
        let two_col_capped = fields.iter().all(|f| {
            matches!(
                f.section,
                FieldSection::Wine | FieldSection::Gpu | FieldSection::Performance
            )
        });
        let col_count =
            bento_column_count(v_rem, groups.len()).min(if two_col_capped { 2 } else { 3 });
        if col_count <= 1 {
            return None;
        }

        let weighted = groups
            .into_iter()
            .map(|group| {
                let collapsed = group.first().is_some_and(|f| {
                    (f.group == "settings.page.advanced" && !self.wine_advanced_expanded)
                        || (f.group == "settings.group.scripts" && !self.scripts_expanded)
                });
                (if collapsed { 1 } else { group_weight(&group) }, group)
            })
            .collect();
        let packed = pack_bento_columns(weighted, col_count);

        let mut row = h_flex().w_full().gap_5().items_start();
        if two_col_capped {
            row = row.max_w(rems(84.));
        }
        for column in packed {
            let mut col_div = v_flex().flex_1().min_w_0();
            for (ix, group) in column.into_iter().enumerate() {
                col_div = col_div.children(self.render_group_panel(
                    &group,
                    GroupLayout {
                        compact_rows,
                        narrow_rail: true,
                        side_by_side: false,
                        first_tight: ix == 0 && first_tight,
                    },
                    window,
                    cx,
                ));
            }
            row = row.child(col_div);
        }
        Some(row)
    }

    /// 1-click resolution preset chips shown beneath paired Gamescope width/height inputs.
    pub(super) fn render_gamescope_resolution_presets(
        &self,
        width_path: &'static str,
        height_path: &'static str,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::Div> {
        if !matches!(width_path, "gamescope.gameWidth" | "gamescope.upscaleWidth") {
            return None;
        }
        let (cur_w, cur_h) = (
            self.string_value(width_path),
            self.string_value(height_path),
        );
        let mut presets: Vec<(&'static str, String, String, String)> = vec![
            ("720p", "720p".into(), "1280".into(), "720".into()),
            ("800p", "800p".into(), "1280".into(), "800".into()),
            ("1080p", "1080p".into(), "1920".into(), "1080".into()),
            ("1440p", "1440p".into(), "2560".into(), "1440".into()),
            ("4k", "4K".into(), "3840".into(), "2160".into()),
        ];
        if let Some(m) = self
            .displays
            .as_deref()
            .and_then(|r| r.displays.iter().find(|d| d.primary).or(r.displays.first()))
            .and_then(|d| d.current.or_else(|| d.modes.first().copied()))
            && m.width >= 640
            && m.height >= 480
        {
            presets.push((
                "native",
                format!("{}×{}", m.width, m.height),
                m.width.to_string(),
                m.height.to_string(),
            ));
        }
        Some(
            h_flex()
                .w_full()
                .px_4()
                .pb_2()
                .gap_1p5()
                .flex_wrap()
                .items_center()
                .children(presets.into_iter().map(move |(slug, label, w, h)| {
                    let variant = if cur_w == w && cur_h == h {
                        CapsuleBtnVariant::Primary
                    } else {
                        CapsuleBtnVariant::Outline
                    };
                    let mut btn = capsule_btn(
                        ElementId::Name(format!("gs-res-{width_path}-{slug}").into()),
                        variant,
                        Size::XSmall,
                        None,
                        Some(label.into()),
                        Box::new(cx.listener(move |this, _, window, cx| {
                            this.write(width_path, Value::String(w.clone()), window, cx);
                            this.write(height_path, Value::String(h.clone()), window, cx);
                        })),
                    );
                    btn.disabled = disabled;
                    btn
                })),
        )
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
}
