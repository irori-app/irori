//! Silent debounced auto-match strip for `Add game` (`SideloadDialog`):
//! when a file or ROM populates the title, resolves the top match silently and
//! renders a 1-line `Match: <Title> [Fill] [Other]` strip for 1-click fill.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    Window, div, rems,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::emulation::LaunchBoxStatus;
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

use crate::dialogs::metadata_fetch::search::{QuickMatchParams, quick_auto_match};
use crate::dialogs::text;

use super::SideloadDialog;

const AUTO_MATCH_DEBOUNCE: Duration = Duration::from_millis(350);

impl SideloadDialog {
    pub(super) fn schedule_auto_match(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cfg!(test) || self.editing.is_some() {
            return;
        }
        let query = text(&self.title, cx);
        if query.trim().len() < 2 || query == self.s.auto_match_query {
            return;
        }
        self.s.auto_match_query = query.clone();
        self.s.auto_match = None;

        let b = backend(cx);
        let app = models(cx).settings.read(cx).app.clone();
        let emulated = self.s.emulated;
        let rom_system = emulated.then(|| self.selected_rom_system(cx)).flatten();
        let has_launchbox = if emulated {
            crate::emulation_store(cx)
                .is_some_and(|s| s.launchbox_status() == LaunchBoxStatus::Ready)
        } else {
            b.launchbox_pc_ready()
        };
        let params = QuickMatchParams {
            sgdb_key: b.cached_steamgrid_api_key(),
            backend: b,
            emulation_store: crate::emulation_store(cx),
            query: query.clone(),
            language: irori_ui::i18n::language(),
            igdb_on: app.igdb,
            gamedb_on: app.gamedb,
            lutris_on: app.lutris,
            emulated,
            rom_system,
            has_launchbox,
        };
        self.s._auto_match_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(AUTO_MATCH_DEBOUNCE).await;
            let Ok(task) = cx.update(|_, cx| {
                irori_ui::state::run_infallible(cx, async move {
                    Box::pin(quick_auto_match(params)).await
                })
            }) else {
                return;
            };
            let found = task.await.flatten();
            this.update_in(cx, |this, _, cx| {
                if text(&this.title, cx) == query {
                    this.s.auto_match = found;
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    pub(super) fn render_auto_match_strip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let matched = self.s.auto_match.as_ref()?;
        let c = UiColors::of(cx);
        let label = t_args(
            "library.sideload.match_found",
            &[("title", &matched.matched_name)],
        );
        Some(
            h_flex()
                .id("sideload-auto-match-strip")
                .w_full()
                .items_center()
                .justify_between()
                .gap_2()
                .px_2p5()
                .py_1p5()
                .rounded(rems(0.6))
                .bg(c.primary.opacity(0.08))
                .border_1()
                .border_color(c.primary.opacity(0.3))
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_1p5()
                        .child(Icon::new(IconName::Sparkles).xsmall().text_color(c.primary))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .font_medium()
                                .text_color(c.fg)
                                .child(label),
                        ),
                )
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap_1()
                        .child(
                            Button::new("sideload-auto-match-fill")
                                .primary()
                                .xsmall()
                                .rounded_full()
                                .label(t("library.sideload.match_fill"))
                                .on_click(cx.listener(|this, _, w, cx| {
                                    if let Some(m) = this.s.auto_match.take() {
                                        this.apply_fetched_metadata(m, w, cx);
                                        cx.notify();
                                    }
                                })),
                        )
                        .child(
                            Button::new("sideload-auto-match-other")
                                .ghost()
                                .xsmall()
                                .rounded_full()
                                .label(t("library.sideload.match_other"))
                                .on_click(cx.listener(|this, _, w, cx| {
                                    this.open_metadata_fetcher(w, cx);
                                })),
                        ),
                )
                .into_any_element(),
        )
    }
}
