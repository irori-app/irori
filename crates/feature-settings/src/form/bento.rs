//! Responsive multi-column Bento column packing for single-section per-game settings.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{Context, ElementId, ParentElement as _, Styled as _, Window, rems};
use serde_json::Value;

use super::render::GroupLayout;
use super::{FormTarget, SettingsForm};
use crate::registry::{FieldKind, FieldSection, FieldSpec, PanelKind};
use crate::widgets::CAPSULE_RADIUS;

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
    /// on `Settings -> Controller -> Test`, matching `Overview` and
    /// `In-game remaps` across all viewport widths (no right-rail jump).
    pub(super) fn render_controller_responsive(
        &self,
        fields: &[&'static FieldSpec],
        compact_rows: bool,
        first_tight: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::Div> {
        let mut controller_group: Vec<&'static FieldSpec> = Vec::new();
        let mut buttons_group: Vec<&'static FieldSpec> = Vec::new();
        let mut other_group: Vec<&'static FieldSpec> = Vec::new();
        for &spec in fields {
            match spec.group {
                "settings.group.controller" => controller_group.push(spec),
                "settings.group.controller_test" => buttons_group.push(spec),
                _ => other_group.push(spec),
            }
        }
        if buttons_group.is_empty() || !other_group.is_empty() {
            return None;
        }

        let top = self.render_group_panel(
            &controller_group,
            GroupLayout {
                compact_rows,
                narrow_rail: false,
                side_by_side: false,
                first_tight,
            },
            window,
            cx,
        );
        let middle = self.render_group_panel(
            &buttons_group,
            GroupLayout {
                compact_rows,
                narrow_rail: false,
                side_by_side: false,
                first_tight: false,
            },
            window,
            cx,
        );
        Some(
            v_flex()
                .w_full()
                .min_w_0()
                .gap_3()
                .children(top)
                .children(middle),
        )
    }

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
        if !matches!(self.target, FormTarget::Game(_) | FormTarget::Defaults) || fields.is_empty() {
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
                        | PanelKind::Replay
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

        let groups = merge_groups_by_key(fields);

        let two_col_capped = fields.iter().all(|f| {
            matches!(
                f.section,
                FieldSection::Wine | FieldSection::Gpu | FieldSection::Performance
            )
        });
        let col_count = if two_col_capped {
            bento_column_count(viewport_rem, groups.len()).min(2)
        } else {
            bento_column_count(viewport_rem, groups.len())
        };
        if col_count <= 1 {
            return None;
        }

        let weighted: Vec<(usize, Vec<&'static FieldSpec>)> = groups
            .into_iter()
            .map(|group| {
                let collapsed_adv = group.first().is_some_and(|f| {
                    (f.group == "settings.page.advanced" && !self.wine_advanced_expanded)
                        || (f.group == "settings.group.scripts" && !self.scripts_expanded)
                });
                let w = if collapsed_adv {
                    1
                } else {
                    group_weight(&group)
                };
                (w, group)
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
                let panel = self.render_group_panel(
                    &group,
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

    /// 1-click resolution preset chips shown beneath paired Gamescope width/height
    /// inputs so players do not have to type four separate pixel values.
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
        let cur_w = self
            .value(width_path)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string();
        let cur_h = self
            .value(height_path)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string();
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
                    let active = cur_w == w && cur_h == h;
                    let btn = if active {
                        Button::new(ElementId::Name(
                            format!("gs-res-{width_path}-{slug}").into(),
                        ))
                        .primary()
                    } else {
                        Button::new(ElementId::Name(
                            format!("gs-res-{width_path}-{slug}").into(),
                        ))
                        .outline()
                    };
                    btn.xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .label(label)
                        .disabled(disabled)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.write(width_path, Value::String(w.clone()), window, cx);
                            this.write(height_path, Value::String(h.clone()), window, cx);
                        }))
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
