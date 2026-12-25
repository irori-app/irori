//! Run stage of [`CollectionModal`]: event-driven progress view that stays
//! alive when the modal closes, supporting Premium auto-download, in-app Nexus
//! companion Free downloads, external `nxm://` links, manual files, and FOMOD
//! prompts.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::notification::Notification;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::{Disableable as _, WindowExt as _, h_flex, v_flex, v_virtual_list};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    PathPromptOptions, ScrollStrategy, Styled as _, Window, div, px,
};
use irori_core::GameId;
use irori_services_mods::{
    CollectionItem, CollectionReport, CollectionRun, FomodPrompt, ModsServiceExt as _,
    can_handle_nxm_links,
};

use crate::fomod_dialog::open_fomod_dialog;
use irori_ui::backend;
use irori_ui::components::{FomodCallbacks, FomodLabels, Pill, PillTone};
use irori_ui::hooks::{NexusModJob, NexusWindowEvent, open_nexus_window};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::visible_size;
use irori_ui::surface::surface_box;
use irori_ui::theme::UiColors;

use super::{
    CollectionModal, CollectionModalStart, LoadState, Stage, btn_ghost, btn_outline, btn_primary,
    muted_xs, open_collection_modal, row_height_rems,
};

const ROW_REMS: f32 = 3.2;

impl CollectionModal {
    pub(super) fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Stage::Preview {
            load: LoadState::Ready(preview),
            optional,
            dedicated_profile,
            ..
        } = &self.stage
        else {
            return;
        };
        let preview = preview.clone();
        let optional = optional.clone();
        let dedicated = *dedicated_profile;
        let run = backend(cx).start_collection_run(&self.game, preview, optional, dedicated);
        self.attach_run(run, window, cx);
    }

    pub(super) fn attach_run(
        &mut self,
        run: Arc<CollectionRun>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stage = Stage::Run { run: run.clone() };
        self.sized_for = (usize::MAX, 0);
        self.followed = None;
        self.start_event_watcher(run.clone(), window, cx);
        self.sync_download_ticker(&run, window, cx);
        cx.notify();
    }

    /// Event-driven watcher awaiting `CollectionRun::wait_change` (zero idle CPU).
    fn start_event_watcher(
        &mut self,
        run: Arc<CollectionRun>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut seen = run.version();
        let rt = backend(cx).runtime().handle().clone();
        self._watcher = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                let run_wait = run.clone();
                let Ok(next_ver) = rt
                    .spawn(async move { run_wait.wait_change(seen).await })
                    .await
                else {
                    break;
                };
                seen = next_ver;
                let finished = run.is_finished();
                let keep_going = this
                    .update_in(cx, |this, w, cx| {
                        this.sync_download_ticker(&run, w, cx);
                        cx.notify();
                    })
                    .is_ok();
                if !keep_going || finished {
                    break;
                }
            }
        }));
    }

    /// Only tick byte-level download progress while an archive is actively downloading.
    fn sync_download_ticker(
        &mut self,
        run: &Arc<CollectionRun>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if run.is_downloading() && !run.is_finished() {
            if self._dl_ticker.is_none() {
                let run_c = run.clone();
                self._dl_ticker = Some(cx.spawn_in(window, async move |this, cx| {
                    while run_c.is_downloading() && !run_c.is_finished() {
                        cx.background_executor()
                            .timer(Duration::from_millis(120))
                            .await;
                        if this.update(cx, |_, cx| cx.notify()).is_err() {
                            break;
                        }
                    }
                    let _ok = this.update(cx, |this, _| {
                        this._dl_ticker = None;
                    });
                }));
            }
        } else {
            self._dl_ticker = None;
        }
    }

    pub(super) fn render_run(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Stage::Run { run } = &self.stage else {
            return div().into_any_element();
        };
        let run = run.clone();
        let report = run.report();
        let (settled, total) = run.progress();
        let c = UiColors::of(cx);
        let free = matches!(&self.user, LoadState::Ready(Some(u)) if !u.is_premium);
        let mut head = v_flex().gap_1().child(
            h_flex()
                .gap_2()
                .items_center()
                .child(div().flex_1().text_sm().child(t_args(
                    "ui.collections.progress",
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
            Ok(r) => div()
                .text_sm()
                .child(t_args(
                    "ui.collections.report",
                    &[
                        ("installed", &r.installed.to_string()),
                        ("present", &r.present.to_string()),
                        ("skipped", &r.skipped.to_string()),
                        ("failed", &r.failed.len().to_string()),
                    ],
                ))
                .into_any_element(),
            Err(e) => div()
                .text_sm()
                .text_color(c.danger)
                .child(e)
                .into_any_element(),
        });

        self.size_rows(total, ROW_REMS, window);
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
        let list_h = run_list_height(window, free_help.is_some(), total);

        v_flex()
            .gap_3()
            .child(head)
            .children(free_help)
            .child(
                surface_box(cx)
                    .id("coll-run-box")
                    .w_full()
                    .h(list_h)
                    .overflow_hidden()
                    .child(list),
            )
            .children(summary)
            .child(muted_xs(t("ui.collections.minimize_hint"), cx))
            .into_any_element()
    }

    fn render_run_button(
        &self,
        report: &Option<Result<CollectionReport, String>>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if report.is_some() {
            let game = self.game.clone();
            btn_outline("coll-close", t("ui.collections.close"))
                .on_click(move |_, w, cx| {
                    backend(cx).clear_finished_collection_run(&game);
                    w.close_dialog(cx);
                })
                .into_any_element()
        } else {
            btn_ghost("coll-cancel", t("ui.collections.cancel"))
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Stage::Run { run } = &this.stage {
                        run.cancel();
                    }
                    cx.notify();
                }))
                .into_any_element()
        }
    }

    fn render_free_help(&self, cx: &mut Context<Self>) -> AnyElement {
        let handler = can_handle_nxm_links().then(|| {
            btn_outline("coll-handler", t("ui.collections.nxm_handler"))
                .disabled(self.handler_set)
                .on_click(cx.listener(|this, _, w, cx| this.set_link_handler(w, cx)))
        });
        h_flex()
            .gap_2()
            .items_center()
            .child(
                muted_xs(t("ui.collections.free_help"), cx)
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
            let _ok = this.update_in(cx, |this, w, cx| {
                match result {
                    Ok(()) => this.handler_set = true,
                    Err(e) => w.push_notification(
                        Notification::error(format!("{}: {e:#}", t("ui.collections.nxm_failed"))),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_run_rows(
        &mut self,
        range: std::ops::Range<usize>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Stage::Run { run } = &self.stage else {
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
                        .h(row_height_rems(ROW_REMS))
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
                        .children(self.item_actions(&run, pos, m.name.clone(), &state, cx))
                        .into_any_element(),
                )
            })
            .collect()
    }

    fn item_actions(
        &self,
        run: &Arc<CollectionRun>,
        pos: usize,
        mod_name: String,
        state: &CollectionItem,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut buttons = Vec::new();
        let open_ext = |id: &'static str, url: String| {
            btn_outline((id, pos), t("ui.collections.open_page"))
                .on_click(move |_, _, cx| cx.open_url(&url))
                .into_any_element()
        };
        match state {
            CollectionItem::NeedsLink {
                domain,
                mod_id,
                page,
                ..
            } => {
                let domain_c = domain.clone();
                let mod_id_c = *mod_id;
                let page_c = page.clone();
                let name_c = mod_name.clone();
                buttons.push(
                    btn_primary(("coll-inapp", pos), t("ui.collections.download_in_irori"))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.open_inapp_nexus(
                                domain_c.clone(),
                                mod_id_c,
                                name_c.clone(),
                                page_c.clone(),
                                w,
                                cx,
                            );
                        }))
                        .into_any_element(),
                );
                buttons.push(open_ext("coll-page", page.clone()));
            }
            CollectionItem::NeedsFile { url, .. } => {
                buttons.extend(url.clone().map(|u| open_ext("coll-page", u)));
                buttons.push(
                    btn_outline(("coll-file", pos), t("ui.collections.pick_file"))
                        .on_click(cx.listener(move |this, _, w, cx| this.pick_file(pos, w, cx)))
                        .into_any_element(),
                );
            }
            CollectionItem::NeedsChoice(prompt) => {
                let prompt = (**prompt).clone();
                let game = self.game.clone();
                let adult = self.adult;
                buttons.push(
                    btn_primary(("coll-choose", pos), t("ui.collections.choose"))
                        .on_click(move |_, w, cx| {
                            open_collection_fomod(game.clone(), adult, prompt.clone(), w, cx);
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
                btn_ghost(("coll-skip", pos), t("ui.collections.skip"))
                    .on_click(move |_, _, _| run.skip(pos))
                    .into_any_element(),
            );
        }
        buttons
    }

    fn open_inapp_nexus(
        &self,
        domain: String,
        mod_id: u64,
        mod_name: String,
        page: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let gid = self.game.clone();
        let d_watch = domain.clone();
        let name_watch = mod_name.clone();
        let b_watch = b.clone();
        b.spawn(async move {
            b_watch
                .watch_nexus_browser_download(&gid, &d_watch, mod_id, &name_watch)
                .await;
        });
        let domain_cb = domain.clone();
        let on_event = Arc::new(
            move |ev: NexusWindowEvent, _w: &mut Window, cx: &mut gpui_kit::App| {
                if matches!(ev, NexusWindowEvent::Installed { .. }) {
                    backend(cx).deliver_collection_companion_done(&domain_cb, mod_id);
                }
            },
        );
        let job = NexusModJob {
            game_id: self.game.clone(),
            domain,
            mod_id,
            mod_name,
            version: None,
            author: None,
            summary: None,
        };
        if open_nexus_window(page.clone(), Some(job), Some(on_event), window, cx).is_none() {
            cx.open_url(&page);
        }
    }

    fn pick_file(&mut self, pos: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Stage::Run { run } = &self.stage else {
            return;
        };
        let run = run.clone();
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("ui.collections.pick_file")),
        });
        cx.spawn_in(window, async move |_, _| {
            if let Ok(Ok(Some(mut paths))) = prompt.await
                && let Some(path) = paths.pop()
            {
                run.provide_file(pos, path);
            }
        })
        .detach();
    }
}

fn open_collection_fomod(
    game: GameId,
    adult: bool,
    prompt: FomodPrompt,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    let labels = FomodLabels {
        back: t("ui.collections.back"),
        next: t("ui.collections.next"),
        install: t("ui.collections.fomod_install"),
        no_description: t("ui.collections.fomod_no_desc"),
        pick_one: t("ui.collections.fomod_pick_one"),
        pick_one_or_none: t("ui.collections.fomod_pick_one_or_none"),
        pick_some: t("ui.collections.fomod_pick_some"),
        all: t("ui.collections.fomod_all"),
        pick_any: t("ui.collections.fomod_pick_any"),
        recommended: t("ui.collections.fomod_recommended"),
        required: t("ui.collections.required_badge"),
        not_usable: t("ui.collections.fomod_not_usable"),
        step_badge: Rc::new(|cur, tot| {
            t_args(
                "ui.collections.fomod_step",
                &[("step", &cur.to_string()), ("total", &tot.to_string())],
            )
        }),
    };
    let game_ok = game.clone();
    let callbacks = FomodCallbacks {
        on_installed: Rc::new(move |_, w, cx| {
            open_collection_modal(
                game_ok.clone(),
                CollectionModalStart::ActiveRun,
                adult,
                w,
                cx,
            );
        }),
        on_error: Rc::new(|e, w, cx| {
            w.push_notification(Notification::error(format!("{e:#}")), cx);
        }),
        on_closed: None,
    };
    open_fomod_dialog("coll-fomod", prompt, labels, callbacks, window, cx);
}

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
        CollectionItem::Waiting => ("ui.collections.state_waiting", PillTone::Neutral),
        CollectionItem::Downloading => ("ui.collections.state_downloading", PillTone::Info),
        CollectionItem::Installing => ("ui.collections.state_installing", PillTone::Info),
        CollectionItem::Done => ("ui.collections.state_done", PillTone::Success),
        CollectionItem::Present => ("ui.collections.state_present", PillTone::Success),
        CollectionItem::Skipped => ("ui.collections.state_skipped", PillTone::Neutral),
        CollectionItem::Failed(_) => ("ui.collections.state_failed", PillTone::Warning),
        CollectionItem::NeedsLink { .. }
        | CollectionItem::NeedsFile { .. }
        | CollectionItem::NeedsChoice(_) => ("ui.collections.state_needs", PillTone::Warning),
    };
    (t(key), tone)
}

fn run_list_height(window: &Window, has_free_help: bool, total: usize) -> gpui_kit::Pixels {
    let vis_h: f32 = visible_size(window).height.into();
    let rem_px: f32 = window.rem_size().into();
    let reserved = if has_free_help { 300.0 } else { 250.0 };
    let max_h = (vis_h - reserved).clamp(112.0, 320.0);
    let natural = (total.max(1) as f32) * ROW_REMS * rem_px;
    px(natural.min(max_h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_row_follows_waiting_mod() {
        let mut items = vec![CollectionItem::Done; 10];
        items.push(CollectionItem::NeedsLink {
            domain: "skyrimspecialedition".into(),
            mod_id: 1,
            file_id: 2,
            page: String::new(),
        });
        items.push(CollectionItem::Waiting);
        assert_eq!(active_row(&items), Some(10));
        assert_eq!(active_row(&[CollectionItem::Done]), None);
    }
}
