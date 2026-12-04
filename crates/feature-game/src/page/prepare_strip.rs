//! Game page install-state loading and hero status strip (including first-launch
//! bundled redistributable offers).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex};
use gpui_kit::{
    AnyElement, AppContext as _, Context, IntoElement, ParentElement, Styled, Window, div, rems,
};
use irori_core::{GameInfo, StatusKind};
use irori_ui::components::ProgressSummary;
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use super::GamePage;
use super::overlay::{self, EosOverlayPanel};
use crate::ops;

impl GamePage {
    /// Data that depends on the game being installed.
    pub(super) fn load_install_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(game) = self.game.clone() else {
            return;
        };
        self.overlay = overlay::applies(&game, cx).then(|| {
            let game = game.clone();
            cx.new(|cx| EosOverlayPanel::new(game, window, cx))
        });
        if game.is_installed && self.setup.is_none() {
            self.setup = irori_ui::hooks::game_setup(self.id.clone(), window, cx);
        }
        if !game.is_installed {
            self.launch_options.clear();
            self.selected_option = None;
            self.files_available = true;
            self.shortcuts_exist = None;
            self.measured_size = None;
            self.needs_prepare = false;
            self.bundled_redists.clear();
            return;
        }
        let b = backend(cx);
        let id = self.id.clone();
        let browser = game.browser_url.is_some();
        let measure = game
            .install
            .as_ref()
            .is_some_and(|i| i.install_size_bytes == 0 && i.install_size.trim().is_empty());
        let task = irori_ui::run(cx, {
            let game = game.clone();
            async move {
                let store = b
                    .store(id.runner)
                    .ok_or_else(|| crate::i18n::store_unavailable(id.runner))?;
                let options = store.launch_options(&id.app_name).await.unwrap_or_default();
                let available = browser || store.is_available(&id.app_name).await;
                let shortcuts = irori_extras::shortcuts::exists(&game).await;
                let size = match measure {
                    true => b.install_folder_size(&id).await,
                    false => None,
                };
                let needs_prepare = b.needs_prepare(&id).await;
                let bundled_redists = b.bundled_redists(&id).await;
                Ok((
                    options,
                    available,
                    shortcuts,
                    size,
                    needs_prepare,
                    bundled_redists,
                ))
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok((options, available, shortcuts, size, needs_prepare, bundled_redists)) =
                task.await
            else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.files_available = available;
                this.shortcuts_exist = Some(shortcuts);
                this.measured_size = size;
                this.needs_prepare = needs_prepare;
                this.bundled_redists = bundled_redists;
                this.set_launch_options(options, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Progress, busy detail or hints below the actions.
    pub(super) fn render_status_line(
        &self,
        game: &GameInfo,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let m = models(cx);
        let status = m.statuses.read(cx).get(&self.id).cloned();
        if let Some(status) = status.filter(|s| {
            s.kind.is_busy() && !matches!(s.kind, StatusKind::Playing | StatusKind::Queued)
        }) {
            return Some(
                div()
                    .max_w(rems(36.))
                    .child(ProgressSummary::new("game-progress", status))
                    .into_any_element(),
            );
        }
        if irori_ui::models::viewer_mode(cx) {
            return None;
        }
        let muted = cx.theme().muted_foreground;
        let online = m.accounts.read(cx).online;
        if game.is_installed && !online && !game.can_run_offline {
            return Some(
                h_flex()
                    .gap_2()
                    .text_sm()
                    .text_color(cx.theme().warning)
                    .child(Icon::new(IconName::WifiOff).small())
                    .child(t("game.page.offline_warning"))
                    .into_any_element(),
            );
        }
        if game.runner() == irori_core::Runner::Sideload
            && !game.is_installed
            && game.browser_url.is_none()
        {
            let path = game
                .install
                .as_ref()
                .map(|i| i.executable.clone())
                .unwrap_or_default();
            return Some(
                div()
                    .text_sm()
                    .text_color(cx.theme().warning)
                    .child(t_args("game.hero.program_missing", &[("path", &path)]))
                    .into_any_element(),
            );
        }
        if !self.files_available && game.is_installed {
            let path = game
                .install_path()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            return Some(
                div()
                    .text_sm()
                    .text_color(cx.theme().warning)
                    .child(t_args("game.hero.files_missing", &[("path", &path)]))
                    .into_any_element(),
            );
        }
        let lib = m.library.read(cx);
        let played_before = lib.playtime_minutes(&self.id) > 0
            || lib
                .user
                .playtime
                .get(&self.id.key())
                .is_some_and(|r| r.extra_seconds > 0 || r.last_played.is_some());
        let matched_bundled: Vec<std::path::PathBuf> =
            if game.is_installed && !played_before && !self.bundled_dismissed {
                self.bundled_redists
                    .iter()
                    .filter(|r| {
                        !r.already_installed
                            && r.match_kind
                                == irori_services::troubleshoot::RedistMatch::RequiredByImports
                    })
                    .map(|r| r.rel_path.clone())
                    .collect()
            } else {
                Vec::new()
            };
        if !matched_bundled.is_empty() {
            let count = matched_bundled.len();
            let id_install = self.id.clone();
            let id_choose = self.id.clone();
            let paths = matched_bundled;
            let page = cx.entity();
            return Some(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .text_xs()
                    .text_color(muted)
                    .child(div().min_w_0().truncate().child(t_args(
                        "game.prepare.inline_matched",
                        &[("count", &count.to_string())],
                    )))
                    .child(
                        Button::new("install-matched-redists")
                            .small()
                            .outline()
                            .icon(IconName::Wrench)
                            .label(t_args(
                                "game.prepare.install_count",
                                &[("count", &count.to_string())],
                            ))
                            .on_click(move |_, window, cx| {
                                ops::install_bundled_redists(
                                    &id_install,
                                    paths.clone(),
                                    window,
                                    cx,
                                )
                                .detach();
                            }),
                    )
                    .child(
                        Button::new("choose-bundled-redists")
                            .small()
                            .ghost()
                            .label(t("game.prepare.choose"))
                            .on_click(move |_, window, cx| {
                                crate::prepare_sheet::open_bundled_redists_sheet(
                                    id_choose.clone(),
                                    window,
                                    cx,
                                );
                            }),
                    )
                    .child(
                        Button::new("dismiss-bundled-redists")
                            .small()
                            .ghost()
                            .icon(IconName::X)
                            .accessibility_label(t("game.common.dismiss"))
                            .on_click(move |_, _, cx| {
                                page.update(cx, |p, cx| p.dismiss_bundled_redists(cx));
                            }),
                    )
                    .into_any_element(),
            );
        }
        if game.is_installed && online && !game.can_run_offline {
            return Some(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(t("game.hero.needs_connection"))
                    .into_any_element(),
            );
        }
        None
    }
}
