//! Shared Details rows dialogs (`open_detail_rows_dialog`,
//! `open_game_detail_rows_dialog`) and the Settings inline panel
//! (`DefaultDetailRowsPanel`) for editing `iroriUi.hiddenDetailRows` and
//! per-game `iroriHiddenDetailRows`.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window,
};
use irori_core::GameId;
use irori_settings_schema::settings::{DetailRow, HIDDEN_DETAIL_ROWS_KEY, toggled_detail_rows};
use irori_ui::components::{
    CapsuleBtn, DetailChipItem, ModalShellSpec, detail_row_chip_group, label_with_tooltip,
    muted_xs, open_modal_shell,
};
use irori_ui::i18n::t;
use irori_ui::theme::UiColors;
use irori_ui::{Route, backend, models, navigate};
use serde_json::Value;

fn game_row_label(row: DetailRow) -> SharedString {
    match row {
        DetailRow::Developer => t("game.details.developer"),
        DetailRow::Publisher => t("game.details.publisher"),
        DetailRow::Series => t("game.details.series"),
        DetailRow::Themes => t("game.details.themes"),
        DetailRow::Tags => t("game.details.tags"),
        DetailRow::SteamTags => t("game.details.steam_tags"),
        DetailRow::LastPlayed => t("game.info.last_played"),
        DetailRow::FirstPlayed => t("game.info.first_played"),
        DetailRow::Account => t("game.info.account"),
        DetailRow::Location => t("game.common.location"),
        DetailRow::Platform => t("game.common.platform"),
        DetailRow::Version => t("game.common.version"),
        DetailRow::Language => t("game.common.language"),
        DetailRow::Wine => "Wine".into(),
        DetailRow::Prefix => t("game.common.prefix"),
        DetailRow::CloudSaves => t("game.info.cloud_saves"),
        DetailRow::Offline => t("game.info.offline_play"),
        DetailRow::Launcher => t("game.info.launcher"),
        DetailRow::HowLongToBeat => "HowLongToBeat".into(),
        DetailRow::Steam => "Steam".into(),
        DetailRow::SteamReception => t("game.reception.title"),
        DetailRow::AgeRating => t("game.age_rating.title"),
        DetailRow::Links => t("game.links.title"),
    }
}

fn settings_row_label(row: DetailRow) -> SharedString {
    match row {
        DetailRow::Developer => t("settings.detail_rows.developer"),
        DetailRow::Publisher => t("settings.detail_rows.publisher"),
        DetailRow::Series => t("settings.detail_rows.series"),
        DetailRow::Themes => t("settings.detail_rows.themes"),
        DetailRow::Tags => t("settings.detail_rows.tags"),
        DetailRow::SteamTags => t("settings.detail_rows.steam_tags"),
        DetailRow::LastPlayed => t("settings.detail_rows.last_played"),
        DetailRow::FirstPlayed => t("settings.detail_rows.first_played"),
        DetailRow::Account => t("settings.detail_rows.account"),
        DetailRow::Location => t("settings.detail_rows.location"),
        DetailRow::Platform => t("settings.detail_rows.platform"),
        DetailRow::Version => t("settings.detail_rows.version"),
        DetailRow::Language => t("settings.detail_rows.language"),
        DetailRow::Wine => "Wine".into(),
        DetailRow::Prefix => t("settings.detail_rows.prefix"),
        DetailRow::CloudSaves => t("settings.detail_rows.cloud_saves"),
        DetailRow::Offline => t("settings.detail_rows.offline_play"),
        DetailRow::Launcher => t("settings.detail_rows.launcher"),
        DetailRow::HowLongToBeat => "HowLongToBeat".into(),
        DetailRow::Steam => "Steam".into(),
        DetailRow::SteamReception => t("settings.detail_rows.steam_reception"),
        DetailRow::AgeRating => t("settings.detail_rows.age_rating"),
        DetailRow::Links => t("settings.detail_rows.links"),
    }
}

/// The global default hidden row ids from `UiPrefs::hidden_detail_rows`.
fn hidden(cx: &App) -> Vec<String> {
    models(cx)
        .settings
        .read(cx)
        .app
        .ui
        .hidden_detail_rows
        .clone()
}

/// The cached per-game Details rows override for `id`, without blocking disk I/O.
fn game_override(id: &GameId, cx: &App) -> Option<Vec<String>> {
    backend(cx)
        .settings
        .cached_overrides(id)
        .and_then(|o| o.hidden_detail_rows())
}

/// Effective hidden row ids for `id`: the game's own override when present,
/// otherwise the global default `UiPrefs::hidden_detail_rows`.
pub fn effective_hidden(id: &GameId, cx: &App) -> Vec<String> {
    game_override(id, cx).unwrap_or_else(|| hidden(cx))
}

/// Open the global default Details rows dialog.
pub fn open_detail_rows_dialog(window: &mut Window, cx: &mut App) {
    let dialog = cx.new(DetailRowsDialog::new_global);
    open_modal_shell(
        ModalShellSpec::new(t("game.details.edit_rows_title"), 29.0),
        Rc::new(move |_, _| dialog.clone().into_any_element()),
        None,
        window,
        cx,
    );
}

/// Open the per-game Details rows dialog for `id`. Changes apply only to this
/// game (`iroriHiddenDetailRows`) and can be reset back to global defaults.
pub fn open_game_detail_rows_dialog(id: GameId, window: &mut Window, cx: &mut App) {
    let dialog = cx.new(|cx| DetailRowsDialog::new_game(id, window, cx));
    open_modal_shell(
        ModalShellSpec::new(t("game.details.edit_game_rows_title"), 29.0),
        Rc::new(move |_, _| dialog.clone().into_any_element()),
        None,
        window,
        cx,
    );
}

enum DialogTarget {
    Global {
        hidden: Vec<String>,
    },
    Game {
        id: GameId,
        override_rows: Option<Vec<String>>,
    },
}

struct DetailRowsDialog {
    target: DialogTarget,
    _sub: Subscription,
}

impl DetailRowsDialog {
    fn new_global(cx: &mut Context<Self>) -> Self {
        let settings = models(cx).settings.clone();
        let sub = cx.observe(&settings, |this, s, cx| {
            if let DialogTarget::Global { hidden } = &mut this.target {
                *hidden = s.read(cx).app.ui.hidden_detail_rows.clone();
            }
            cx.notify();
        });
        Self {
            target: DialogTarget::Global { hidden: hidden(cx) },
            _sub: sub,
        }
    }

    fn new_game(id: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = models(cx).settings.clone();
        let cached = backend(cx).settings.cached_overrides(&id);
        let override_rows = cached.as_ref().and_then(|o| o.hidden_detail_rows());
        let sub = cx.observe(&settings, |this, _, cx| {
            if let DialogTarget::Game { id, override_rows } = &mut this.target {
                *override_rows = game_override(id, cx);
            }
            cx.notify();
        });
        let this = Self {
            target: DialogTarget::Game {
                id: id.clone(),
                override_rows,
            },
            _sub: sub,
        };
        if cached.is_none() {
            let b = backend(cx);
            let task = irori_ui::run(cx, async move {
                let svc = b.settings.clone();
                b.spawn_blocking(move || svc.overrides(&id).hidden_detail_rows())
                    .await
                    .map_err(anyhow::Error::from)
            });
            cx.spawn_in(window, async move |weak, cx| {
                if let Ok(loaded) = task.await {
                    weak.update(cx, |this, cx| {
                        if let DialogTarget::Game { override_rows, .. } = &mut this.target
                            && override_rows.is_none()
                        {
                            *override_rows = loaded;
                            cx.notify();
                        }
                    })
                    .ok();
                }
            })
            .detach();
        }
        this
    }

    fn current_hidden(&self, cx: &App) -> Vec<String> {
        match &self.target {
            DialogTarget::Global { hidden } => hidden.clone(),
            DialogTarget::Game { override_rows, .. } => {
                override_rows.clone().unwrap_or_else(|| hidden(cx))
            }
        }
    }

    fn has_custom(&self) -> bool {
        match &self.target {
            DialogTarget::Global { hidden } => !hidden.is_empty(),
            DialogTarget::Game { override_rows, .. } => override_rows.is_some(),
        }
    }

    fn persist_global(&self, next: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let saver = b.clone();
            b.spawn_blocking(move || {
                saver
                    .settings
                    .update_app(|s| s.ui.hidden_detail_rows = next)
            })
            .await
            .map_err(anyhow::Error::from)
        });
        Self::notify_on_err(task, window, cx);
    }

    fn persist_game(
        &self,
        id: GameId,
        next: Option<Vec<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx);
        let task = irori_ui::run(cx, async move {
            let saver = b.clone();
            b.spawn_blocking(move || {
                saver
                    .settings
                    .set_game_value(&id, HIDDEN_DETAIL_ROWS_KEY, next.map(Value::from));
            })
            .await
            .map_err(anyhow::Error::from)
        });
        Self::notify_on_err(task, window, cx);
    }

    fn notify_on_err(
        task: irori_ui::BackendTask<anyhow::Result<()>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |_, cx| {
            if let Err(e) = task.await
                && let Err(err) = cx.update(|window, cx| {
                    window.push_notification(
                        Notification::error(format!("{e:#}")).title(t("game.details.rows_failed")),
                        cx,
                    )
                })
            {
                tracing::debug!("push detail-rows error notification failed: {err:#}");
            }
        })
        .detach();
    }

    fn set(&mut self, row: DetailRow, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        let next = toggled_detail_rows(&self.current_hidden(cx), row, shown);
        let global = hidden(cx);
        match &mut self.target {
            DialogTarget::Global { hidden } => {
                *hidden = next.clone();
                cx.notify();
                self.persist_global(next, window, cx);
            }
            DialogTarget::Game { id, override_rows } => {
                let id = id.clone();
                let stored = (next != global).then_some(next);
                *override_rows = stored.clone();
                cx.notify();
                self.persist_game(id, stored, window, cx);
            }
        }
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &mut self.target {
            DialogTarget::Global { hidden } => {
                hidden.clear();
                cx.notify();
                self.persist_global(Vec::new(), window, cx);
            }
            DialogTarget::Game { id, override_rows } => {
                let id = id.clone();
                *override_rows = None;
                cx.notify();
                self.persist_game(id, None, window, cx);
            }
        }
    }

    fn render_group(
        &self,
        title: SharedString,
        rows: &[DetailRow],
        current: &[String],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let items = rows
            .iter()
            .map(|&row| {
                let on = row.shown_in(current);
                DetailChipItem {
                    id: SharedString::from(format!("detail-row-{}", row.id())),
                    label: game_row_label(row),
                    active: on,
                    on_click: Box::new(cx.listener(move |this, _, window, cx| {
                        this.set(row, !on, window, cx);
                    })),
                }
            })
            .collect();
        detail_row_chip_group(Some(title), items, cx)
    }
}

impl Render for DetailRowsDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = UiColors::of(cx);
        let current = self.current_hidden(cx);
        let setup_rows = DetailRow::setup_group();
        let is_game = matches!(self.target, DialogTarget::Game { .. });
        let custom = self.has_custom();

        v_flex()
            .gap_4()
            .children(is_game.then(|| {
                muted_xs(
                    t(if custom {
                        "game.details.game_rows_custom"
                    } else {
                        "game.details.game_rows_inherited"
                    }),
                    cx,
                )
            }))
            .child(self.render_group(
                t("game.info.details"),
                DetailRow::DETAIL_GROUP,
                &current,
                cx,
            ))
            .child(self.render_group(t("game.details.group_setup"), &setup_rows, &current, cx))
            .child(
                h_flex()
                    .pt_2()
                    .border_t_1()
                    .border_color(colors.hairline)
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .children(custom.then(|| {
                                gpui_kit::div()
                                    .debug_selector(|| "detail-rows-reset".into())
                                    .child(CapsuleBtn {
                                        icon: Some(IconName::RotateCcw),
                                        on_click: Some(Box::new(cx.listener(
                                            |this, _, window, cx| this.reset(window, cx),
                                        ))),
                                        ..CapsuleBtn::ghost(
                                            "detail-rows-reset",
                                            t("game.details.reset_rows"),
                                        )
                                    })
                            }))
                            .children(is_game.then(|| CapsuleBtn {
                                icon: Some(IconName::Settings2),
                                on_click: Some(Box::new(|_, window, cx| {
                                    window.close_dialog(cx);
                                    navigate(Route::Settings("appearance".into()), cx);
                                })),
                                ..CapsuleBtn::ghost(
                                    "detail-rows-open-defaults",
                                    t("game.details.edit_defaults"),
                                )
                            })),
                    )
                    .child(CapsuleBtn {
                        on_click: Some(Box::new(|_, window, cx| window.close_dialog(cx))),
                        ..CapsuleBtn::primary("detail-rows-done", t("game.details.done"))
                    }),
            )
    }
}

/// Inline toggle-chip panel controlling which Details and Installation & setup
/// rows appear by default across Game Page views (`Settings -> Appearance`).
pub struct DefaultDetailRowsPanel {
    _sub: Subscription,
}

impl DefaultDetailRowsPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let settings = models(cx).settings.clone();
        Self {
            _sub: cx.observe(&settings, |_, _, cx| cx.notify()),
        }
    }

    fn persist(next: Vec<String>, cx: &mut App) {
        let b = backend(cx);
        irori_ui::state::run_infallible(cx, async move {
            let saver = b.clone();
            if let Err(e) = b
                .spawn_blocking(move || {
                    saver
                        .settings
                        .update_app(|s| s.ui.hidden_detail_rows = next);
                })
                .await
            {
                tracing::warn!("saving default detail rows failed: {e:#}");
            }
        })
        .detach();
    }

    fn render_group(
        title: SharedString,
        rows: &[DetailRow],
        hidden: &[String],
        cx: &App,
    ) -> AnyElement {
        let items = rows
            .iter()
            .map(|&row| {
                let on = row.shown_in(hidden);
                let current = hidden.to_vec();
                DetailChipItem {
                    id: SharedString::from(format!("settings-detail-row-{}", row.id())),
                    label: settings_row_label(row),
                    active: on,
                    on_click: Box::new(move |_, _, cx| {
                        let next = toggled_detail_rows(&current, row, !on);
                        Self::persist(next, cx);
                    }),
                }
            })
            .collect();
        detail_row_chip_group(Some(title), items, cx)
    }
}

impl Render for DefaultDetailRowsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hidden = hidden(cx);
        let setup_rows = DetailRow::setup_group();

        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .child(label_with_tooltip(
                t("settings.field.panel_default_detail_rows.label"),
                Some((
                    SharedString::new_static("panel.default-detail-rows"),
                    t("settings.field.panel_default_detail_rows.tip"),
                )),
                cx,
            ))
            .children((!hidden.is_empty()).then(|| CapsuleBtn {
                icon: Some(IconName::RotateCcw),
                on_click: Some(Box::new(|_, _, cx| Self::persist(Vec::new(), cx))),
                ..CapsuleBtn::ghost("default-detail-rows-reset", t("settings.detail_rows.reset"))
            }));

        v_flex()
            .id("panel-default-detail-rows")
            .debug_selector(|| "panel-default-detail-rows".into())
            .w_full()
            .gap_3()
            .child(header)
            .child(Self::render_group(
                t("settings.detail_rows.group_details"),
                DetailRow::DETAIL_GROUP,
                &hidden,
                cx,
            ))
            .child(Self::render_group(
                t("settings.detail_rows.group_setup"),
                &setup_rows,
                &hidden,
                cx,
            ))
    }
}
