//! "Edit time played…": adjust a game's total playtime (`Backend::set_playtime`)
//! or log, edit, and remove dated (`YYYY-MM-DD`) and monthly (`YYYY-MM`) manual
//! play sessions stored in `sessions.jsonl` for Activity and Year in Review.

mod parse;
mod render;
#[cfg(test)]
mod tests;

use std::rc::Rc;

use chrono::Local;
use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::{
    App, AppContext as _, Context, Entity, Focusable as _, IntoElement as _, SharedString,
    Subscription, Window,
};
use irori_core::GameId;
use irori_services_backups::{BackupsServiceExt as _, ManualSession, ManualSessionDate};
use irori_ui::components::{ModalShellSpec, PillTone, open_modal_shell};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use parse::{
    ManualPrecision, convert_date_input, default_date_input, format_date_input, parse_duration,
    parse_manual_date, parse_positive_duration,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum DialogTab {
    #[default]
    Total,
    Sessions,
}

/// Open the upgraded "Edit time played…" dialog for `id`.
pub fn open_playtime_dialog(id: GameId, window: &mut Window, cx: &mut App) {
    crate::init();
    let (title, total, counted, edited) = {
        let library = models(cx).library.read(cx);
        let title = library
            .snapshot
            .get(&id)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| id.app_name.to_string());
        let key = id.key();
        let total = library
            .user
            .playtime
            .get(&key)
            .map_or(0, irori_services::userdata::record_seconds);
        let counted = library.user.counted_seconds(&key);
        let edited = library.user.playtime_adjust.contains_key(&key);
        (title, total, counted, edited)
    };
    let dialog = cx.new(|cx| PlaytimeDialog::new(id, total, counted, edited, window, cx));
    let focus = dialog.read(cx).hours.focus_handle(cx);
    let body_entity = dialog.clone();
    let spec = ModalShellSpec {
        icon: Some((IconName::Clock, PillTone::Primary)),
        ..ModalShellSpec::new(
            t_args("library.playtime_edit.title", &[("title", &title)]),
            31.0,
        )
    };
    open_modal_shell(
        spec,
        Rc::new(move |_, _| body_entity.clone().into_any_element()),
        None,
        window,
        cx,
    );
    window.defer(cx, move |w, cx| focus.focus(w, cx));
}

pub(crate) struct PlaytimeDialog {
    id: GameId,
    tab: DialogTab,
    counted: u64,
    edited: bool,
    hours: Entity<InputState>,
    minutes: Entity<InputState>,
    invalid_total: bool,
    precision: ManualPrecision,
    date_input: Entity<InputState>,
    log_hours: Entity<InputState>,
    log_minutes: Entity<InputState>,
    invalid_log: bool,
    editing_id: Option<String>,
    entries: Vec<ManualSession>,
    loading_entries: bool,
    saving: bool,
    _subscriptions: Vec<Subscription>,
}

impl PlaytimeDialog {
    pub(crate) fn new(
        id: GameId,
        total: u64,
        counted: u64,
        edited: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let minutes_total = total / 60;
        let hours = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("0")
                .default_value((minutes_total / 60).to_string())
        });
        let minutes = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("0")
                .default_value((minutes_total % 60).to_string())
        });
        let today = Local::now().date_naive();
        let date_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("YYYY-MM-DD")
                .default_value(default_date_input(ManualPrecision::Day, today))
        });
        let log_hours = cx.new(|cx| InputState::new(window, cx).placeholder("0"));
        let log_minutes = cx.new(|cx| InputState::new(window, cx).placeholder("0"));

        let submit_total =
            |this: &mut Self, e: &InputEvent, window: &mut Window, cx: &mut Context<Self>| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    this.save_total(window, cx);
                }
            };
        let submit_log =
            |this: &mut Self, e: &InputEvent, window: &mut Window, cx: &mut Context<Self>| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    this.save_manual_entry(window, cx);
                }
            };
        let subscriptions = vec![
            cx.subscribe_in(&hours, window, move |this, _, e, window, cx| {
                submit_total(this, e, window, cx)
            }),
            cx.subscribe_in(&minutes, window, move |this, _, e, window, cx| {
                submit_total(this, e, window, cx)
            }),
            cx.subscribe_in(&date_input, window, move |this, _, e, window, cx| {
                submit_log(this, e, window, cx)
            }),
            cx.subscribe_in(&log_hours, window, move |this, _, e, window, cx| {
                submit_log(this, e, window, cx)
            }),
            cx.subscribe_in(&log_minutes, window, move |this, _, e, window, cx| {
                submit_log(this, e, window, cx)
            }),
        ];
        let mut dialog = Self {
            id,
            tab: DialogTab::Total,
            counted,
            edited,
            hours,
            minutes,
            invalid_total: false,
            precision: ManualPrecision::Day,
            date_input,
            log_hours,
            log_minutes,
            invalid_log: false,
            editing_id: None,
            entries: Vec::new(),
            loading_entries: true,
            saving: false,
            _subscriptions: subscriptions,
        };
        dialog.reload_entries(false, window, cx);
        dialog
    }

    fn reload_entries(
        &mut self,
        sync_total_inputs: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (b, id) = (backend(cx), self.id.clone());
        let task = irori_ui::run(cx, async move {
            let reader = b.clone();
            b.spawn_blocking(move || {
                let entries = reader.list_manual_sessions(&id);
                let user = reader.userdata.snapshot();
                let key = id.key();
                let total = user
                    .playtime
                    .get(&key)
                    .map_or(0, irori_services::userdata::record_seconds);
                let counted = user.counted_seconds(&key);
                let edited = user.playtime_adjust.contains_key(&key);
                (entries, total, counted, edited)
            })
            .await
            .map_err(anyhow::Error::from)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.loading_entries = false;
                if let Ok((entries, total, counted, edited)) = result {
                    this.entries = entries;
                    this.counted = counted;
                    this.edited = edited;
                    if sync_total_inputs {
                        let mins = total / 60;
                        this.hours
                            .update(cx, |s, cx| s.set_value((mins / 60).to_string(), window, cx));
                        this.minutes
                            .update(cx, |s, cx| s.set_value((mins % 60).to_string(), window, cx));
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn set_tab(&mut self, tab: DialogTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab == tab {
            return;
        }
        self.tab = tab;
        self.invalid_total = false;
        self.invalid_log = false;
        let focus = match tab {
            DialogTab::Total => self.hours.focus_handle(cx),
            DialogTab::Sessions => self.date_input.focus_handle(cx),
        };
        window.defer(cx, move |w, cx| focus.focus(w, cx));
        cx.notify();
    }

    pub(crate) fn set_precision(
        &mut self,
        precision: ManualPrecision,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.precision == precision {
            return;
        }
        self.precision = precision;
        self.invalid_log = false;
        let current = self.date_input.read(cx).value().to_string();
        let next = convert_date_input(&current, precision, Local::now().date_naive());
        let placeholder = match precision {
            ManualPrecision::Day => "YYYY-MM-DD",
            ManualPrecision::Month => "YYYY-MM",
        };
        self.date_input.update(cx, |state, cx| {
            state.set_placeholder(placeholder, window, cx);
            state.set_value(next, window, cx);
        });
        cx.notify();
    }

    pub(super) fn start_editing(
        &mut self,
        entry: &ManualSession,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let precision = match entry.date {
            ManualSessionDate::Day(_) => ManualPrecision::Day,
            ManualSessionDate::Month { .. } => ManualPrecision::Month,
        };
        self.precision = precision;
        self.editing_id = Some(entry.id.clone());
        self.invalid_log = false;
        let date_str = format_date_input(entry.date);
        let placeholder = match precision {
            ManualPrecision::Day => "YYYY-MM-DD",
            ManualPrecision::Month => "YYYY-MM",
        };
        let mins = entry.seconds / 60;
        self.date_input.update(cx, |s, cx| {
            s.set_placeholder(placeholder, window, cx);
            s.set_value(date_str, window, cx);
        });
        self.log_hours
            .update(cx, |s, cx| s.set_value((mins / 60).to_string(), window, cx));
        self.log_minutes
            .update(cx, |s, cx| s.set_value((mins % 60).to_string(), window, cx));
        let focus = self.log_hours.focus_handle(cx);
        window.defer(cx, move |w, cx| focus.focus(w, cx));
        cx.notify();
    }

    pub(super) fn cancel_editing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing_id = None;
        self.invalid_log = false;
        self.log_hours
            .update(cx, |s, cx| s.set_value(SharedString::default(), window, cx));
        self.log_minutes
            .update(cx, |s, cx| s.set_value(SharedString::default(), window, cx));
        let today = Local::now().date_naive();
        let next = default_date_input(self.precision, today);
        self.date_input
            .update(cx, |s, cx| s.set_value(next, window, cx));
        cx.notify();
    }

    pub(crate) fn save_total(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hours = self.hours.read(cx).value().to_string();
        let minutes = self.minutes.read(cx).value().to_string();
        match parse_duration(&hours, &minutes) {
            Some(seconds) => self.write_total(Some(seconds), window, cx),
            None => {
                self.invalid_total = true;
                cx.notify();
            }
        }
    }

    pub(super) fn write_total(
        &mut self,
        seconds: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saving {
            return;
        }
        self.saving = true;
        self.invalid_total = false;
        cx.notify();
        let (b, id) = (backend(cx), self.id.clone());
        let task = irori_ui::run(cx, async move {
            let writer = b.clone();
            b.spawn_blocking(move || writer.set_playtime(&id, seconds))
                .await
                .map_err(anyhow::Error::from)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.saving = false;
                match result {
                    Ok(()) => window.close_dialog(cx),
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("library.playtime_edit.failed")),
                        cx,
                    ),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn save_manual_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let raw_date = self.date_input.read(cx).value().to_string();
        let raw_hours = self.log_hours.read(cx).value().to_string();
        let raw_minutes = self.log_minutes.read(cx).value().to_string();
        let Some(date) = parse_manual_date(self.precision, &raw_date) else {
            self.invalid_log = true;
            cx.notify();
            return;
        };
        let Some(seconds) = parse_positive_duration(&raw_hours, &raw_minutes) else {
            self.invalid_log = true;
            cx.notify();
            return;
        };
        self.saving = true;
        self.invalid_log = false;
        cx.notify();
        let (b, id, editing_id) = (backend(cx), self.id.clone(), self.editing_id.clone());
        let task = irori_ui::run(cx, async move {
            let writer = b.clone();
            b.spawn_blocking(move || match editing_id {
                Some(old_id) => writer.edit_manual_session(&id, &old_id, date, seconds),
                None => writer.add_manual_session(&id, date, seconds),
            })
            .await
            .map_err(anyhow::Error::from)?
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.saving = false;
                match result {
                    Ok(_) => {
                        this.cancel_editing(window, cx);
                        this.reload_entries(true, window, cx);
                    }
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("library.playtime_edit.failed")),
                        cx,
                    ),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn remove_manual_entry(
        &mut self,
        manual_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saving {
            return;
        }
        self.saving = true;
        cx.notify();
        let (b, id) = (backend(cx), self.id.clone());
        let deleting_id = manual_id.clone();
        let task = irori_ui::run(cx, async move {
            let writer = b.clone();
            b.spawn_blocking(move || writer.remove_manual_session(&id, &deleting_id))
                .await
                .map_err(anyhow::Error::from)?
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.saving = false;
                match result {
                    Ok(_) => {
                        if this.editing_id.as_deref() == Some(manual_id.as_str()) {
                            this.cancel_editing(window, cx);
                        }
                        this.reload_entries(true, window, cx);
                    }
                    Err(e) => window.push_notification(
                        Notification::error(format!("{e:#}"))
                            .title(t("library.playtime_edit.failed")),
                        cx,
                    ),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}
