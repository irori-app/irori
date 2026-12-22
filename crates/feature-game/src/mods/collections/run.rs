//! A collection being installed: progress, and what each mod waits for.

use std::sync::Arc;

use gpui_kit::component::progress::Progress;
use gpui_kit::component::{Disableable as _, WindowExt as _, h_flex, v_flex, v_virtual_list};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    ScrollStrategy, Styled as _, Window, div, rems,
};
use irori_services::{CollectionItem, CollectionRun};
use irori_ui::backend;
use irori_ui::components::{Pill, PillTone};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::surface_box;
use irori_ui::theme::UiColors;

use super::{CollectionsDialog, RunStage, Stage};
use crate::load::Load;
use crate::mods::{btn_ghost, btn_outline, muted_xs};
use crate::ops::{notify_error, notify_success, pick_path};

/// Height of one mod's row, in rems.
const ROW_REMS: f32 = 3.2;
/// Rows shown before the list scrolls.
const VISIBLE_ROWS: usize = 8;

impl CollectionsDialog {
    /// Install the collection with the optional mods picked.
    pub(super) fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Stage::Preview {
            load: Load::Ready(preview),
            optional,
            ..
        } = &self.stage
        else {
            return;
        };
        let preview = preview.clone();
        let run = CollectionRun::new(&preview, optional);
        self.stage = Stage::Run(RunStage {
            run: run.clone(),
            report: None,
        });
        self.sized_for = usize::MAX;
        self.followed = None;
        self.start_ticker(window, cx);
        let (b, game) = (backend(cx), self.game.clone());
        let task = irori_ui::run(cx, async move {
            b.install_collection(&game, &preview, &run).await
        });
        spawn_finish(task, window, cx);
    }

    pub(super) fn render_run(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Stage::Run(RunStage { run, report }) = &self.stage else {
            return div().into_any_element();
        };
        let (run, report) = (run.clone(), report.clone());
        let (settled, total) = run.progress();
        let c = UiColors::of(cx);
        let free = matches!(&self.user, Load::Ready(Some(u)) if !u.is_premium);
        let mut head = v_flex().gap_1().child(
            h_flex()
                .gap_2()
                .items_center()
                .child(div().flex_1().text_sm().child(t_args(
                    "game.mods.coll_progress",
                    &[
                        ("done", &settled.to_string()),
                        ("total", &total.to_string()),
                    ],
                )))
                .child(self.render_run_button(&report, cx)),
        );
        let overall = if total == 0 {
            0.
        } else {
            settled as f32 / total as f32
        };
        head = head.child(Progress::new("coll-progress").value(overall * 100.));
        if let Some(f) = run.download.fraction().filter(|_| report.is_none()) {
            head = head.child(Progress::new("coll-file-progress").value(f * 100.));
        }
        let free_help = (free && report.is_none()).then(|| self.render_free_help(cx));
        let summary = report.map(|r| match r {
            Ok(r) => v_flex()
                .gap_1()
                .child(div().text_sm().child(t_args(
                    "game.mods.coll_report",
                    &[
                        ("installed", &r.installed.to_string()),
                        ("present", &r.present.to_string()),
                        ("skipped", &r.skipped.to_string()),
                        ("failed", &r.failed.len().to_string()),
                    ],
                )))
                .into_any_element(),
            Err(e) => div()
                .text_sm()
                .text_color(c.danger)
                .child(e)
                .into_any_element(),
        });
        self.size_rows(total, ROW_REMS, window);
        // Keep the mod being worked on (and its buttons) in view, but only
        // when it changes, so the user can still scroll.
        let active = active_row(&run.items());
        if let Some(pos) = active.filter(|p| self.followed != Some(*p)) {
            self.followed = Some(pos);
            self.run_scroll.scroll_to_item(pos, ScrollStrategy::Center);
        }
        let list = v_virtual_list(
            cx.entity(),
            "coll-run",
            self.sizes.clone(),
            move |this, range, _, cx| this.render_run_rows(range, cx),
        )
        .track_scroll(&self.run_scroll)
        .size_full();
        v_flex()
            .gap_3()
            .child(head)
            .children(free_help)
            .child(
                surface_box(cx)
                    .id("coll-run-box")
                    .w_full()
                    .h(rems(ROW_REMS * total.min(VISIBLE_ROWS) as f32))
                    .overflow_hidden()
                    .child(list),
            )
            .children(summary)
            .child(muted_xs(t("game.mods.coll_close_hint"), cx))
            .into_any_element()
    }

    fn render_run_button(
        &self,
        report: &Option<Result<irori_services::CollectionReport, String>>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if report.is_some() {
            btn_outline("coll-close", t("game.mods.coll_close"))
                .on_click(|_, w, cx| w.close_dialog(cx))
                .into_any_element()
        } else {
            btn_ghost("coll-cancel", t("game.mods.coll_cancel"))
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Stage::Run(r) = &this.stage {
                        r.run.cancel();
                    }
                    cx.notify();
                }))
                .into_any_element()
        }
    }

    /// For a free account: how to get each file, and the link handler.
    fn render_free_help(&self, cx: &mut Context<Self>) -> AnyElement {
        let handler = irori_services::mods::can_handle_nxm_links().then(|| {
            btn_outline("coll-handler", t("game.mods.nexus_links_button"))
                .disabled(self.handler_set)
                .on_click(cx.listener(|this, _, w, cx| this.set_link_handler(w, cx)))
        });
        h_flex()
            .gap_2()
            .items_center()
            .child(
                muted_xs(t("game.mods.coll_free_help"), cx)
                    .flex_1()
                    .min_w_0(),
            )
            .children(handler)
            .into_any_element()
    }

    fn set_link_handler(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.handle_nxm_links().await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, w, cx| {
                match result {
                    Ok(()) => this.handler_set = true,
                    Err(e) => notify_error(w, cx, t("game.mods.nexus_links_failed"), &e),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn render_run_rows(
        &mut self,
        range: std::ops::Range<usize>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Stage::Run(RunStage { run, .. }) = &self.stage else {
            return Vec::new();
        };
        let run = run.clone();
        let c = UiColors::of(cx);
        range
            .filter_map(|pos| {
                let m = run.mods().get(pos)?;
                let state = run.item(pos)?;
                let (label, tone) = state_label(&state);
                let note = match &state {
                    CollectionItem::Failed(why) => why.clone(),
                    CollectionItem::NeedsFile { instructions, .. } => instructions.clone(),
                    _ => m.version.clone(),
                };
                Some(
                    h_flex()
                        .h(rems(ROW_REMS))
                        .px_2()
                        .gap_2()
                        .items_center()
                        .when(pos > 0, |r| r.border_t_1().border_color(c.hairline))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(div().truncate().text_sm().child(m.name.clone()))
                                .child(muted_xs(note, cx).truncate()),
                        )
                        .child(Pill::tonal(label, tone))
                        .children(self.item_actions(&run, pos, &state, cx))
                        .into_any_element(),
                )
            })
            .collect()
    }

    /// The buttons of a mod that waits for the user, and "Skip".
    fn item_actions(
        &self,
        run: &Arc<CollectionRun>,
        pos: usize,
        state: &CollectionItem,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut buttons = Vec::new();
        let open = |id: &'static str, url: String| {
            btn_outline((id, pos), t("game.mods.coll_open_page"))
                .on_click(move |_, _, cx| cx.open_url(&url))
                .into_any_element()
        };
        match state {
            CollectionItem::NeedsLink { page } => buttons.push(open("coll-page", page.clone())),
            CollectionItem::NeedsFile { url, .. } => {
                buttons.extend(url.clone().map(|u| open("coll-page", u)));
                buttons.push(
                    btn_outline(("coll-file", pos), t("game.mods.coll_pick_file"))
                        .on_click(cx.listener(move |this, _, w, cx| this.pick_file(pos, w, cx)))
                        .into_any_element(),
                );
            }
            CollectionItem::NeedsChoice(prompt) => {
                let prompt = (**prompt).clone();
                buttons.push(
                    btn_outline(("coll-choose", pos), t("game.mods.coll_choose"))
                        .on_click(move |_, w, cx| {
                            crate::mods::fomod::open_fomod_dialog(prompt.clone(), w, cx)
                        })
                        .into_any_element(),
                );
            }
            _ => {}
        }
        if matches!(
            state,
            CollectionItem::NeedsLink { .. }
                | CollectionItem::NeedsFile { .. }
                | CollectionItem::NeedsChoice(_)
        ) {
            let run = run.clone();
            buttons.push(
                btn_ghost(("coll-skip", pos), t("game.mods.coll_skip"))
                    .on_click(move |_, _, _| run.skip(pos))
                    .into_any_element(),
            );
        }
        buttons
    }

    fn pick_file(&mut self, pos: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Stage::Run(RunStage { run, .. }) = &self.stage else {
            return;
        };
        let run = run.clone();
        let pick = pick_path(window, cx, false, t("game.mods.pick_archive"));
        cx.spawn_in(window, async move |_, _| {
            if let Some(path) = pick.await {
                run.provide_file(pos, path);
            }
        })
        .detach();
    }
}

/// The mod the run is busy with or waits for the user on.
fn active_row(items: &[CollectionItem]) -> Option<usize> {
    items.iter().position(|i| {
        matches!(
            i,
            CollectionItem::Downloading
                | CollectionItem::Installing
                | CollectionItem::NeedsLink { .. }
                | CollectionItem::NeedsFile { .. }
                | CollectionItem::NeedsChoice(_)
        )
    })
}

fn state_label(state: &CollectionItem) -> (gpui_kit::SharedString, PillTone) {
    let (key, tone) = match state {
        CollectionItem::Waiting => ("game.mods.coll_state_waiting", PillTone::Neutral),
        CollectionItem::Downloading => ("game.mods.coll_state_downloading", PillTone::Info),
        CollectionItem::Installing => ("game.mods.coll_state_installing", PillTone::Info),
        CollectionItem::Done => ("game.mods.coll_state_done", PillTone::Success),
        CollectionItem::Present => ("game.mods.coll_state_present", PillTone::Success),
        CollectionItem::Skipped => ("game.mods.coll_state_skipped", PillTone::Neutral),
        CollectionItem::Failed(_) => ("game.mods.coll_state_failed", PillTone::Warning),
        CollectionItem::NeedsLink { .. }
        | CollectionItem::NeedsFile { .. }
        | CollectionItem::NeedsChoice(_) => ("game.mods.coll_state_needs", PillTone::Warning),
    };
    (t(key), tone)
}

/// When the install ends, keep its report and say how it went.
fn spawn_finish(
    task: irori_ui::BackendTask<anyhow::Result<irori_services::CollectionReport>>,
    window: &mut Window,
    cx: &mut Context<CollectionsDialog>,
) {
    cx.spawn_in(window, async move |this, cx| {
        let result = task.await;
        this.update_in(cx, |this, w, cx| {
            this._ticker = None;
            match &result {
                Ok(r) if r.failed.is_empty() && !r.cancelled => notify_success(
                    w,
                    cx,
                    t_args(
                        "game.mods.coll_report",
                        &[
                            ("installed", &r.installed.to_string()),
                            ("present", &r.present.to_string()),
                            ("skipped", &r.skipped.to_string()),
                            ("failed", "0"),
                        ],
                    ),
                ),
                Ok(_) => {}
                Err(e) => notify_error(w, cx, t("game.mods.install_failed"), e),
            }
            if let Stage::Run(r) = &mut this.stage {
                r.report = Some(result.map_err(|e| format!("{e:#}")));
            }
            cx.notify();
        })
        .ok();
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_follows_a_waiting_mod_below_the_visible_rows() {
        let mut items = vec![CollectionItem::Done; VISIBLE_ROWS + 2];
        items.push(CollectionItem::NeedsLink {
            page: String::new(),
        });
        items.push(CollectionItem::Waiting);
        assert_eq!(active_row(&items), Some(VISIBLE_ROWS + 2));
        assert_eq!(active_row(&[CollectionItem::Done]), None);
    }
}
