//! Keep alerts and recovery actions outside the authored pair.
use super::*;
use irori_ui::pack_theme::{scene, scenes::Dashboard};

pub(super) fn themed_sections(
    summary: Option<AnyElement>,
    tasks: Option<AnyElement>,
    window: &Window,
    cx: &App,
) -> (bool, f32, Option<AnyElement>, Option<AnyElement>) {
    let plan = Dashboard::resolve(
        scene::desktop("desktop.downloads", cx),
        scene::facts(window),
        scene::safety(window, cx),
        true,
        1.,
    );
    let accent = cx.theme().primary;
    let summary =
        summary.map(|v| scene::animate(v, "downloads-summary", plan.summary, accent, true));
    let tasks = tasks.map(|v| scene::animate(v, "downloads-tasks", plan.rows, accent, true));
    match (summary, tasks) {
        (Some(summary), Some(tasks)) if plan.split == Some(true) => {
            let pair = irori_ui::components::panels::panel_pair(
                plan.rows_first,
                plan.gap,
                plan.split.unwrap_or(false),
                summary,
                tasks,
            );
            (false, plan.gap, None, Some(pair.into_any_element()))
        }
        (summary, tasks) => (!plan.rows_first, plan.gap, summary, tasks),
    }
}
